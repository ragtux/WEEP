//! Delve and standalone js-debug announce the loopback port chosen by the OS
//! on stdout. Wait for it off the UI thread; requests queue until connected.

use crate::transport::{self, Incoming, Wake};
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpStream};
use std::process::ChildStdout;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub(crate) type Address = Arc<OnceLock<SocketAddr>>;

pub(crate) struct Connection {
    pub out: Sender<Vec<u8>>,
    pub incoming: Receiver<Incoming>,
}

fn connect(
    address: SocketAddr,
    outgoing: Receiver<Vec<u8>>,
    incoming: Sender<Incoming>,
    wake: Wake,
) -> std::io::Result<()> {
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(1))?;
    stream.set_nodelay(true)?;
    transport::spawn_reader(Box::new(stream.try_clone()?), incoming, wake);
    transport::spawn_writer(Box::new(stream), outgoing);
    Ok(())
}

pub(crate) fn child(address: SocketAddr, wake: Wake) -> std::io::Result<Connection> {
    let (out, outgoing) = channel();
    let (incoming, rx) = channel();
    connect(address, outgoing, incoming, wake)?;
    Ok(Connection { out, incoming: rx })
}

pub(crate) fn announced(
    stdout: ChildStdout,
    outgoing: Receiver<Vec<u8>>,
    incoming: Sender<Incoming>,
    errors: Sender<String>,
    wake: Wake,
) -> Address {
    let address = Address::default();
    let published = address.clone();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        let bound = lines.by_ref().map_while(Result::ok).find_map(|line| {
            let endpoint = line
                .strip_prefix("DAP server listening at: ")
                .or_else(|| line.strip_prefix("Debug server listening at "))?;
            endpoint
                .trim()
                .parse::<SocketAddr>()
                .ok()
                .filter(|a| a.ip().is_loopback())
        });
        let result = match bound {
            Some(bound) => {
                let _ = published.set(bound);
                connect(bound, outgoing, incoming, wake.clone()).map_err(|e| e.to_string())
            }
            None => {
                drop(incoming);
                Err("the adapter exited without announcing a loopback port".into())
            }
        };
        if let Err(e) = result {
            let _ = errors.send(e);
            wake();
            return;
        }
        for line in lines.map_while(Result::ok) {
            if errors.send(line).is_err() {
                break;
            }
            wake();
        }
    });
    address
}
