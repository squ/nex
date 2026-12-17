//! Rex control and terminal WebSockets. Both use the configured server's origin.
use std::collections::VecDeque;
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message, WebSocket, client_tls_with_config};
use url::Url;

pub(super) const TERMINAL: &str = "rex.data.terminal.v1";
const CONTROL: &str = "rex.control.v1";
const TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const READ_INTERVAL: Duration = Duration::from_millis(40);
pub(super) type Socket = WebSocket<MaybeTlsStream<TcpStream>>;
pub(super) type Result<T> = std::result::Result<T, String>;

pub(super) fn endpoint(address: &str) -> Result<Url> {
    let mut url = Url::parse(address).map_err(|_| "Enter a valid Rex server URL.".to_owned())?;
    let scheme = match url.scheme() {
        "http" => "ws",
        "https" => "wss",
        _ => return Err("Enter an http:// or https:// Rex server URL.".into()),
    };
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err("Enter a Rex server URL with a host and without credentials.".into());
    }
    url.set_scheme(scheme).map_err(|_| "Invalid Rex server URL scheme.")?;
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

pub(super) fn open(base: &Url, path: &str, protocol: &'static str) -> Result<Socket> {
    let mut url = base.clone();
    url.set_path(&format!("{}/api/{path}", base.path().trim_end_matches('/')));
    let mut request = url.as_str().into_client_request().map_err(|e| e.to_string())?;
    request
        .headers_mut()
        .insert(SEC_WEBSOCKET_PROTOCOL, protocol.parse().unwrap());

    let authority = (
        url.host_str().unwrap().trim_matches(['[', ']']),
        url.port_or_known_default().unwrap(),
    );
    let addrs: Vec<_> = authority.to_socket_addrs().map_err(|e| e.to_string())?.collect();
    let deadline = Instant::now() + TIMEOUT;
    let mut error = "No address found for the Rex server.".to_owned();
    for address in addrs {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let stream = match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => stream,
            Err(e) => {
                error = e.to_string();
                continue;
            }
        };
        stream.set_nodelay(true).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        let (mut socket, _) = client_tls_with_config(request, stream, None, None).map_err(|e| e.to_string())?;
        let tcp = match socket.get_mut() {
            MaybeTlsStream::Plain(stream) => stream,
            MaybeTlsStream::NativeTls(stream) => stream.get_mut(),
            _ => return Err("Unsupported Rex WebSocket transport.".into()),
        };
        tcp.set_read_timeout(Some(READ_INTERVAL)).map_err(|e| e.to_string())?;
        return Ok(socket);
    }
    Err(error)
}

pub(super) fn read(socket: &mut Socket) -> Result<Option<Message>> {
    match socket.read() {
        Ok(Message::Close(_)) => Err("The Rex server closed the WebSocket.".into()),
        Ok(Message::Ping(_)) => {
            socket.flush().map_err(|e| e.to_string())?;
            Ok(None)
        }
        Ok(msg) => Ok(Some(msg)),
        Err(Error::Io(e)) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub(super) struct Control {
    socket: Socket,
    next_id: u64,
    pub events: VecDeque<Value>,
    pub client: String,
    pub revision: u32,
}

impl Control {
    pub fn connect(base: &Url) -> Result<Self> {
        let mut control = Self {
            socket: open(base, "control", CONTROL)?,
            next_id: 0,
            events: VecDeque::new(),
            client: String::new(),
            revision: 0,
        };
        control.write(json!({
            "type": "hello", "api_revision": 31,
            "client": { "kind": "app", "platform": std::env::consts::OS, "name": "Nex", "version": env!("CARGO_PKG_VERSION") }
        }))?;
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if let Some(message) = control.read_json()? {
                if message["type"] != "welcome" {
                    return Err(format!("Rex rejected the connection: {}", message["error"]));
                }
                control.client = message["client"]["id"]
                    .as_str()
                    .ok_or("Rex did not send a client ID.")?
                    .into();
                control.revision = message["api_revision"].as_u64().unwrap_or_default() as u32;
                return Ok(control);
            }
        }
        Err("Timed out waiting for the Rex server.".into())
    }

    fn write(&mut self, value: Value) -> Result<()> {
        self.socket
            .send(Message::Text(value.to_string().into()))
            .map_err(|e| e.to_string())
    }

    fn read_json(&mut self) -> Result<Option<Value>> {
        match read(&mut self.socket)? {
            Some(Message::Text(text)) => serde_json::from_str(&text).map(Some).map_err(|e| e.to_string()),
            _ => Ok(None),
        }
    }

    pub fn poll(&mut self) -> Result<bool> {
        let Some(message) = self.read_json()? else {
            return Ok(false);
        };
        if message["type"] == "event" {
            self.events.push_back(message["payload"].clone());
        }
        Ok(true)
    }

    pub fn send(&mut self, method: &str, payload: Value) -> Result<String> {
        self.next_id += 1;
        let id = self.next_id.to_string();
        self.write(json!({ "type": "request", "id": id, "method": method, "payload": payload }))?;
        Ok(id)
    }

    pub fn call(&mut self, method: &str, payload: Value) -> Result<Value> {
        let id = self.send(method, payload)?;
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            let Some(message) = self.read_json()? else { continue };
            match message["type"].as_str() {
                Some("event") => self.events.push_back(message["payload"].clone()),
                Some("response") if message["id"] == id => {
                    if let Some(error) = message.get("error") {
                        let detail = error["message"]
                            .as_str()
                            .or_else(|| error["code"].as_str())
                            .unwrap_or("request refused");
                        let code = error["code"].as_str().unwrap_or("error");
                        return Err(format!("{method}: {detail} ({code})"));
                    }
                    return Ok(message["payload"].clone());
                }
                _ => {}
            }
        }
        Err(format!("Timed out waiting for {method}."))
    }
}
