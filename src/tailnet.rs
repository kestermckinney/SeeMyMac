//! A Tailscale node inside the app, for a device with no Tailscale VPN of its own.
//!
//! The iPhone app runs one (ios/tailnet, Go's tsnet) and registers it with [`set`]; the desktop
//! never does, and relies on the installed Tailscale as before. The node works in userspace, so the
//! system cannot route to the tailnet: a connection to a peer it knows goes through the node instead,
//! relayed over a socket on 127.0.0.1 so the protocol code still gets an ordinary `TcpStream` or
//! `UdpSocket`.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4, TcpStream};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// The built-in node, as the app provides it.
pub trait Node: Send + Sync {
    /// The tailnet address of the peer `host` names (a tailnet IP, a MagicDNS name or a peer's host
    /// name), when the node should carry connections to it.
    fn resolve(&self, host: &str) -> Option<IpAddr>;
    /// A stream to `ip:port` through the node.
    fn dial(&self, ip: IpAddr, port: u16, timeout: Duration) -> io::Result<TcpStream>;
    /// Relay datagrams between the node's own tailnet address at `port` and `peer`, through the
    /// returned loopback address: what is sent there goes to `peer`, and what `peer` sends back
    /// arrives from it. The relay stops when the returned value is dropped.
    fn udp_relay(&self, port: u16, peer: SocketAddrV4) -> io::Result<UdpRelay>;
}

/// A UDP relay through the node; see [`Node::udp_relay`].
pub struct UdpRelay {
    /// Where to send datagrams meant for the peer, and where its replies come from.
    pub addr: SocketAddrV4,
    close: Option<Box<dyn FnOnce() + Send>>,
}

impl UdpRelay {
    pub fn new(addr: SocketAddrV4, close: impl FnOnce() + Send + 'static) -> Self {
        Self { addr, close: Some(Box::new(close)) }
    }
}

impl Drop for UdpRelay {
    fn drop(&mut self) {
        if let Some(c) = self.close.take() {
            c();
        }
    }
}

static NODE: RwLock<Option<Arc<dyn Node>>> = RwLock::new(None);

/// Register the app's node, or remove it with `None`.
pub fn set(node: Option<Arc<dyn Node>>) {
    *NODE.write().unwrap() = node;
}

/// The node and the peer's tailnet address, when a connection to `host` should go through the node.
pub fn route(host: &str) -> Option<(Arc<dyn Node>, IpAddr)> {
    let node = NODE.read().unwrap().clone()?;
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    let ip = node.resolve(host)?;
    Some((node, ip))
}

/// The node and the peer's tailnet IPv4 address, for Apple High Performance (IPv4 only).
pub fn route_v4(host: &str) -> Option<(Arc<dyn Node>, Ipv4Addr)> {
    match route(host)? {
        (node, IpAddr::V4(v4)) => Some((node, v4)),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::{SocketAddr, TcpListener};
    use std::sync::Mutex;

    /// Serialises the tests that register a node: there is only one.
    pub(crate) static LOCK: Mutex<()> = Mutex::new(());

    /// A stand-in node: knows `name` as `tail_ip`, and "dials" a real listener on 127.0.0.1.
    pub(crate) struct FakeNode {
        pub name: &'static str,
        pub tail_ip: IpAddr,
        pub target: SocketAddr,
        pub dialled: Mutex<Vec<(IpAddr, u16)>>,
    }

    impl Node for FakeNode {
        fn resolve(&self, host: &str) -> Option<IpAddr> {
            (host.eq_ignore_ascii_case(self.name) || host == self.tail_ip.to_string()).then_some(self.tail_ip)
        }
        fn dial(&self, ip: IpAddr, port: u16, timeout: Duration) -> io::Result<TcpStream> {
            self.dialled.lock().unwrap().push((ip, port));
            TcpStream::connect_timeout(&self.target, timeout)
        }
        fn udp_relay(&self, _port: u16, peer: SocketAddrV4) -> io::Result<UdpRelay> {
            Ok(UdpRelay::new(peer, || {}))
        }
    }

    #[test]
    fn connections_to_peers_the_node_knows_go_through_it() {
        let _g = LOCK.lock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let node = Arc::new(FakeNode { name: "pauls-imac", tail_ip: "100.108.34.100".parse().unwrap(), target: listener.local_addr().unwrap(), dialled: Mutex::new(vec![]) });
        set(Some(node.clone()));
        let mut tried = vec![];
        let s = crate::dial::connect("Pauls-iMac", 5900, |a| tried.push(*a));
        set(None);
        assert!(s.is_ok(), "{:?}", s.err());
        assert_eq!(*node.dialled.lock().unwrap(), vec![("100.108.34.100".parse().unwrap(), 5900)]);
        assert_eq!(tried, vec!["100.108.34.100:5900".parse().unwrap()]);
        // Without a node, or for a host it does not know, nothing is routed.
        assert!(route("pauls-imac").is_none());
        set(Some(node));
        assert!(route("192.168.1.126").is_none());
        assert!(route_v4("[100.108.34.100]").is_some());
        set(None);
    }

    #[test]
    fn a_relay_stops_when_dropped() {
        let stopped = Arc::new(Mutex::new(false));
        let s = stopped.clone();
        let r = UdpRelay::new("127.0.0.1:1".parse().unwrap(), move || *s.lock().unwrap() = true);
        assert!(!*stopped.lock().unwrap());
        drop(r);
        assert!(*stopped.lock().unwrap());
    }
}
