use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use nex_core::client::ClientEvent;
use nex_core::emu::Emulator;
use nex_core::proto::*;
use nex_core::server::{ServerConfig, start};

use super::Connection;

fn wait<T>(rx: &Receiver<ClientEvent>, mut check: impl FnMut(ServerMsg) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("Rex did not send the expected message")
        {
            ClientEvent::Message(msg) => {
                if let Some(result) = check(msg) {
                    return result;
                }
            }
            ClientEvent::Closed(error) => panic!("Rex disconnected: {error:?}"),
        }
    }
}

fn reply(rx: &Receiver<ClientEvent>, request_id: u64) -> Reply {
    wait(rx, |msg| match msg {
        ServerMsg::Reply { id, reply } if id == request_id => Some(reply),
        _ => None,
    })
}

#[test]
fn rex_remote_workspace() {
    // With NEX_TEST_REX_ADDRESS set, run the same scenario against a dedicated
    // original Rex server. Otherwise use nexd's Rex-compatible listener.
    let address = std::env::var("NEX_TEST_REX_ADDRESS").ok();
    let server = address.is_none().then(|| {
        start(ServerConfig {
            publish_endpoint: false,
            initial_session: false,
            rex_listen: vec!["127.0.0.1:0".into()],
            ..ServerConfig::default()
        })
        .unwrap()
    });
    let address = address.unwrap_or_else(|| format!("http://{}", server.as_ref().unwrap().rex_endpoints[0]));
    let (tx, rx) = channel();
    let conn = Connection::connect(address.clone(), move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    let request_id = conn.request(Request::CreateSession {
        name: Some("nex-remote-client-test".into()),
        cwd: None,
        command: Some(vec!["/bin/sh".into()]),
    });
    let Reply::Session(session, tab, pane) = reply(&rx, request_id) else {
        panic!("Rex did not create a session");
    };
    wait(&rx, |msg| match msg {
        ServerMsg::Model(model) if model.session(session).is_some_and(|s| s.active_tab == tab) => Some(()),
        _ => None,
    });
    conn.send(ClientMsg::Attach { pane });
    let mut emu = wait(&rx, |msg| match msg {
        ServerMsg::Snapshot { pane: id, data, .. } if id == pane => Some(Emulator::from_snapshot(&data, 200).unwrap()),
        _ => None,
    });
    conn.send(ClientMsg::Resize {
        pane,
        cols: 91,
        rows: 31,
    });
    conn.send(ClientMsg::Input {
        pane,
        data: b"printf '%s%s\\n' nex-remote -output\r".to_vec(),
    });
    let mut resized = false;
    wait(&rx, |msg| {
        match msg {
            ServerMsg::Resized {
                pane: id,
                cols: 91,
                rows: 31,
            } if id == pane => {
                resized = true;
                emu.resize(91, 31);
            }
            ServerMsg::Snapshot { pane: id, cols, rows, data } if id == pane => {
                resized = (cols, rows) == (91, 31);
                emu = Emulator::from_snapshot(&data, 200).unwrap();
            }
            ServerMsg::Output { pane: id, data } if id == pane => emu.feed(&data),
            _ => {}
        }
        (resized && emu.text().contains("nex-remote-output")).then_some(())
    });

    let request_id = conn.request(Request::Split {
        pane,
        direction: SplitDirection::Right,
        share: None,
        cwd: None,
    });
    let Reply::Pane(split) = reply(&rx, request_id) else {
        panic!("Rex did not split a pane");
    };
    wait(&rx, |msg| match msg {
        ServerMsg::Model(model)
            if model
                .tab(tab)
                .is_some_and(|(_, win)| win.layout.panes() == [pane, split]) =>
        {
            Some(())
        }
        _ => None,
    });
    let (other_tx, other_rx) = channel();
    let other = Connection::connect(address, move |event| {
        let _ = other_tx.send(event);
    })
    .unwrap();
    let other_id = wait(&other_rx, |msg| match msg {
        ServerMsg::Model(model) => model
            .sessions
            .iter()
            .find(|s| s.name == "nex-remote-client-test" && s.tabs.iter().any(|tab| tab.layout.panes().len() == 2))
            .map(|session| session.id),
        _ => None,
    });
    let request_id = other.request(Request::RenameSession {
        session: other_id,
        name: "nex-renamed-remotely".into(),
    });
    assert_eq!(reply(&other_rx, request_id), Reply::Ok);
    wait(&rx, |msg| match msg {
        ServerMsg::Model(model) if model.session(session).is_some_and(|s| s.name == "nex-renamed-remotely") => Some(()),
        _ => None,
    });
    drop(other);
    let request_id = conn.request(Request::CloseSession { session });
    assert_eq!(reply(&rx, request_id), Reply::Ok);
    wait(&rx, |msg| match msg {
        ServerMsg::Model(model) if model.session(session).is_none() => Some(()),
        _ => None,
    });
    drop(conn);
    if let Some(server) = server {
        server.shutdown();
    }
}
