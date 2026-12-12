//! The only way out for a worker (§5.1, §15): a tunnel that goes to the hosts the
//! worker's manifest names and nowhere else.
//!
//! A worker's sockets are limited to this proxy's one port, and it may not make
//! UDP sockets, so it cannot resolve a name or reach a host itself. It asks the
//! proxy for `CONNECT host:port`; the proxy checks the pair against that worker's
//! list, resolves the name, refuses any address that is not a public one, and
//! joins the two ends. TLS stays between the worker's program and the site, so
//! the proxy never sees what is said, only where it goes.
//!
//! The list is fixed by whoever starts the proxy, from the Integrator's
//! manifest. There is one proxy per worker, so one worker's hosts are not
//! another's.

use std::{
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// A destination a worker may reach: exactly this host, on exactly this port.
/// There is no wildcard: a name that covers a family of hosts covers hosts the
/// manifest's author never looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub host: &'static str,
    pub port: u16,
}

const HEAD_LIMIT: usize = 4096;
const CONNECT_WITHIN: Duration = Duration::from_secs(5);
/// A tunnel that has said nothing for this long is over.
const IDLE: Duration = Duration::from_secs(30);
/// How many tunnels at once. A worker asks for one or two.
const MOST: usize = 16;

pub struct Proxy {
    port: u16,
}

impl Proxy {
    /// Starts listening on a loopback port the system picks. The thread ends
    /// with the process: a proxy is as long-lived as the daemon that owns it.
    pub fn start(allowed: Vec<Allowed>) -> std::io::Result<Self> {
        Self::start_where(allowed, public)
    }

    /// `start`, with the rule for which addresses may be connected to. Only the
    /// tests give anything but `public`, to reach a server on this machine.
    fn start_where(allowed: Vec<Allowed>, reach: fn(IpAddr) -> bool) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let allowed = Arc::new(allowed);
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if open.fetch_add(1, Ordering::SeqCst) >= MOST {
                    open.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let (allowed, open) = (Arc::clone(&allowed), Arc::clone(&open));
                std::thread::spawn(move || {
                    let _ = tunnel(stream, &allowed, reach);
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Ok(Self { port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

/// The request line of a CONNECT, if that is what the head is.
fn target(head: &[u8]) -> Option<(String, u16)> {
    let line = std::str::from_utf8(head).ok()?.lines().next()?;
    let mut parts = line.split(' ');
    if parts.next()? != "CONNECT" {
        return None;
    }
    let (host, port) = parts.next()?.rsplit_once(':')?;
    Some((host.to_ascii_lowercase(), port.parse().ok()?))
}

fn refuse(mut client: TcpStream, status: &str) -> std::io::Result<()> {
    client.write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n").as_bytes())
}

fn tunnel(
    mut client: TcpStream,
    allowed: &[Allowed],
    reach: fn(IpAddr) -> bool,
) -> std::io::Result<()> {
    client.set_read_timeout(Some(CONNECT_WITHIN))?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= HEAD_LIMIT || client.read(&mut byte)? == 0 {
            return refuse(client, "400 Bad Request");
        }
        head.push(byte[0]);
    }
    let Some((host, port)) = target(&head) else {
        return refuse(client, "405 Method Not Allowed");
    };
    if !allowed.iter().any(|a| a.host == host && a.port == port) {
        return refuse(client, "403 Forbidden");
    }
    // Only a public address is connected to, whatever the name resolves to, so a
    // name that points at this machine or its network (a rebinding) gets nowhere.
    let Some(address) = (host.as_str(), port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut all| all.find(|a| reach(a.ip())))
    else {
        return refuse(client, "502 Bad Gateway");
    };
    let Ok(server) = TcpStream::connect_timeout(&address, CONNECT_WITHIN) else {
        return refuse(client, "502 Bad Gateway");
    };
    client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
    client.set_read_timeout(Some(IDLE))?;
    server.set_read_timeout(Some(IDLE))?;
    let (mut from_client, mut to_server) = (client.try_clone()?, server.try_clone()?);
    let (mut from_server, mut to_client) = (server, client);
    let upstream = std::thread::spawn(move || {
        let _ = std::io::copy(&mut from_client, &mut to_server);
        let _ = to_server.shutdown(std::net::Shutdown::Write);
    });
    let _ = std::io::copy(&mut from_server, &mut to_client);
    let _ = to_client.shutdown(std::net::Shutdown::Both);
    let _ = upstream.join();
    Ok(())
}

/// Whether an address is one on the public internet. Everything a local service,
/// a router or the machine itself could be is refused.
pub(crate) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            // An IPv4 address in IPv6 clothes is judged as the IPv4 it is.
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || first & 0xfe00 == 0xfc00 // unique local
                || first & 0xffc0 == 0xfe80 // link local
                || v6 == Ipv6Addr::LOCALHOST)
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // shared address space
        || (a == 192 && b == 0) // protocol assignments
        || (a == 198 && (b == 18 || b == 19)) // benchmarking
        || a >= 240)
}

/// The proxy a worker is told to use, as the host starts it and the worker
/// reads it. The one place the two ends agree on the name.
pub const PROXY_VARIABLE: &str = "MANIFOLD_PROXY_PORT";

/// The proxy port the host gave this worker, if it did.
pub fn proxy_port() -> Option<u16> {
    std::env::var(PROXY_VARIABLE).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(proxy: &Proxy, head: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, proxy.port())).unwrap();
        stream.write_all(head.as_bytes()).unwrap();
        let mut said = String::new();
        let _ = stream.read_to_string(&mut said);
        said.lines().next().unwrap_or("").to_string()
    }

    #[test]
    fn only_the_listed_host_and_port_and_only_public_addresses_are_reached() {
        // A local server the proxy must not reach even when its name is listed:
        // `localhost` is on the list, and it resolves to this machine.
        let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let local_port = local.local_addr().unwrap().port();
        let proxy = Proxy::start(vec![
            Allowed {
                host: "localhost",
                port: local_port,
            },
            Allowed {
                host: "example.test",
                port: 443,
            },
        ])
        .unwrap();

        let line = |host: &str, port: u16| format!("CONNECT {host}:{port} HTTP/1.1\r\n\r\n");
        assert!(
            ask(&proxy, &line("evil.test", 443)).contains("403"),
            "not listed"
        );
        assert!(
            ask(&proxy, &line("example.test", 8443)).contains("403"),
            "listed host, another port"
        );
        assert!(
            ask(&proxy, &line("localhost", local_port)).contains("502"),
            "listed, but not a public address"
        );
        assert!(
            ask(&proxy, "GET http://example.test/ HTTP/1.1\r\n\r\n").contains("405"),
            "only a tunnel"
        );
        assert!(
            ask(&proxy, &"X".repeat(5000)).contains("400"),
            "an over-long head"
        );
    }

    #[test]
    fn a_listed_destination_is_joined_both_ways() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut peer, _) = server.accept().unwrap();
            let mut buf = [0u8; 5];
            peer.read_exact(&mut buf).unwrap();
            peer.write_all(&buf.map(|b| b.to_ascii_uppercase()))
                .unwrap();
        });
        let proxy = Proxy::start_where(
            vec![Allowed {
                host: "127.0.0.1",
                port,
            }],
            |_| true,
        )
        .unwrap();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, proxy.port())).unwrap();
        stream
            .write_all(format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut head = vec![0u8; 39];
        stream.read_exact(&mut head).unwrap();
        assert!(head.starts_with(b"HTTP/1.1 200"));
        stream.write_all(b"hello").unwrap();
        let mut back = [0u8; 5];
        stream.read_exact(&mut back).unwrap();
        assert_eq!(&back, b"HELLO");
    }

    #[test]
    fn what_is_not_public_is_not_public() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "172.16.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "93.184.216.34", "2606:4700::1111"] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
    }
}
