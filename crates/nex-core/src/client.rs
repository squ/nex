//! A client connection to a Rex server: blocking I/O on threads of its
//! own, messages delivered to the caller's sink as they arrive.

use std::io::{self, BufReader, BufWriter};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::paths::{self, Endpoint};
use crate::proto::*;

/// What the connection reports.
#[derive(Debug)]
pub enum ClientEvent {
    Message(ServerMsg),
    /// The connection ended; `None` when it closed cleanly.
    Closed(Option<String>),
}

#[derive(Clone)]
pub struct Connection {
    tx: Sender<ClientMsg>,
    next_id: Arc<AtomicU64>,
    pub client_id: ClientId,
    pub info: ServerInfo,
    pub address: String,
}

impl Connection {
    /// Connects and says hello; `sink` gets every message after the
    /// welcome, on the connection's reader thread.
    pub fn connect(
        address: &str,
        token: &str,
        client_name: &str,
        sink: impl Fn(ClientEvent) + Send + 'static,
    ) -> io::Result<Connection> {
        let addr = address
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no address"))?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        stream.set_nodelay(true)?;
        let mut writer = BufWriter::new(stream.try_clone()?);
        let mut reader = BufReader::with_capacity(256 * 1024, stream);
        write_frame(
            &mut writer,
            &ClientMsg::Hello { protocol: PROTOCOL_VERSION, token: token.into(), client_name: client_name.into() },
        )?;
        let (client_id, info) = match read_frame::<_, ServerMsg>(&mut reader)? {
            Some(ServerMsg::Welcome { client, info }) => (client, info),
            Some(ServerMsg::Rejected { reason }) => {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
            }
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "the server did not welcome this client")),
        };
        let (tx, rx) = channel::<ClientMsg>();
        thread::Builder::new().name("nex-client-out".into()).spawn(move || {
            while let Ok(msg) = rx.recv() {
                if write_frame(&mut writer, &msg).is_err() {
                    break;
                }
            }
            // Dropping the sender also wakes the reader on its cloned stream.
            let _ = writer.get_ref().shutdown(Shutdown::Both);
        })?;
        thread::Builder::new().name("nex-client-in".into()).spawn(move || {
            loop {
                match read_frame::<_, ServerMsg>(&mut reader) {
                    Ok(Some(msg)) => sink(ClientEvent::Message(msg)),
                    Ok(None) => {
                        sink(ClientEvent::Closed(None));
                        break;
                    }
                    Err(e) => {
                        sink(ClientEvent::Closed(Some(e.to_string())));
                        break;
                    }
                }
            }
        })?;
        Ok(Connection { tx, next_id: Arc::new(AtomicU64::new(1)), client_id, info, address: address.into() })
    }

    pub fn send(&self, msg: ClientMsg) -> bool {
        self.tx.send(msg).is_ok()
    }

    /// Sends a request; its reply arrives as [`ServerMsg::Reply`] with the
    /// returned id.
    pub fn request(&self, request: Request) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(ClientMsg::Request { id, request });
        id
    }
}

/// How a client found its server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A server already running (`server.json`).
    Running,
    /// A `nexd` this client started; it keeps running after the client.
    Spawned,
    /// A server inside this process, for when no `nexd` is available; it
    /// ends with the process.
    Embedded,
}

/// Where a `nexd` binary may be: `NEX_SERVER_BIN`, beside this program,
/// the source tree's build output, `PATH`.
pub fn find_server_binary() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "nexd.exe" } else { "nexd" };
    if let Some(p) = std::env::var_os("NEX_SERVER_BIN").map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    if let Ok(me) = std::env::current_exe()
        && let Some(dir) = me.parent()
    {
        let p = dir.join(exe);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(dir) = option_env!("NEX_SOURCE_ROOT") {
        for profile in ["release", "debug"] {
            let p = PathBuf::from(dir).join("crates/nexd/target").join(profile).join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    crate::server::which(exe)
}

fn try_endpoint(ep: &Endpoint) -> bool {
    ep.address
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .is_some_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(400)).is_ok())
}

/// Finds the local server, starting one when none runs: a detached `nexd`
/// when one is installed, else a server in this process.
pub fn ensure_local_server() -> io::Result<(Endpoint, Origin)> {
    if let Some(ep) = paths::read_endpoint()
        && try_endpoint(&ep)
    {
        return Ok((ep, Origin::Running));
    }
    if std::env::var_os("NEX_NO_DAEMON").is_none()
        && let Some(bin) = find_server_binary()
    {
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--detach-child");
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
            cmd.creation_flags(0x0000_0008 | 0x0000_0200 | 0x0800_0000);
        }
        if cmd.spawn().is_ok() {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ep) = paths::read_endpoint()
                    && try_endpoint(&ep)
                {
                    return Ok((ep, Origin::Spawned));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let handle = crate::server::start(crate::server::ServerConfig::default())?;
    let ep = handle.endpoint.clone();
    // The embedded server lives as long as the process.
    std::mem::forget(handle);
    Ok((ep, Origin::Embedded))
}
