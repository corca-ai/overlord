//! Who may talk to the daemon over loopback. On Linux the owner of the connecting
//! socket is read from `/proc/net/tcp`; other systems publish no such table, so
//! every connection there is treated as it was before this check existed.

use std::net::{IpAddr, SocketAddr};
use std::os::unix::fs::MetadataExt;

/// Created by `tailscaled` in a root-owned directory, so its owner is the uid that
/// runs the `tailscale serve` proxy and cannot be imitated by another local user.
const TAILSCALED_SOCKET: &str = "/run/tailscale/tailscaled.sock";

#[derive(Debug, PartialEq)]
enum Peer {
    /// The daemon's own user: a local browser or command.
    Own,
    /// The reverse proxy, which names the tailnet user it forwards for.
    Proxy,
    /// Another local user.
    Other,
    /// Not a loopback connection, or a system without a socket table.
    Unknown,
}

pub(super) struct Access {
    port: u16,
    own_uid: u32,
    /// `OVERLORD_PROXY_UID`; the owner of the tailscaled socket when unset.
    proxy_uid: Option<u32>,
    /// `OVERLORD_ALLOWED_LOGINS`, lowercased; empty admits every tailnet user.
    logins: Vec<String>,
}

/// An address as the kernel prints it in `/proc/net/tcp` and `/proc/net/tcp6`.
fn cell(addr: SocketAddr) -> String {
    let words = |bytes: &[u8]| -> String {
        let (words, _) = bytes.as_chunks::<4>();
        words
            .iter()
            .map(|w| format!("{:08X}", u32::from_ne_bytes(*w)))
            .collect()
    };
    let ip = match addr.ip() {
        IpAddr::V4(ip) => words(&ip.octets()),
        IpAddr::V6(ip) => words(&ip.octets()),
    };
    format!("{ip}:{:04X}", addr.port())
}

/// Uid owning the socket connected from `client` to our port. Anything but
/// exactly one such socket is no answer.
fn owner(table: &str, client: SocketAddr, port: u16) -> Option<u32> {
    let (local, remote) = (cell(client), format!(":{port:04X}"));
    let mut found = table.lines().filter_map(|line| {
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        (fields.len() > 7 && fields[1] == local && fields[2].ends_with(&remote)).then(|| fields[7].parse::<u32>().ok())
    });
    match (found.next(), found.next()) {
        (Some(uid), None) => uid,
        _ => None,
    }
}

/// Whether the client the proxy forwards for is this machine itself. The proxy sets
/// `X-Forwarded-For` to the address the connection came from and discards any value
/// the client sent, and only an address of this machine can be bound here.
fn same_host(forwarded: &str) -> bool {
    let source = forwarded.rsplit(',').next().unwrap_or_default().trim();
    source
        .parse::<IpAddr>()
        .is_ok_and(|ip| std::net::UdpSocket::bind((ip, 0)).is_ok())
}

fn parse_logins(list: &str) -> Vec<String> {
    list.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|login| !login.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

impl Access {
    pub(super) fn from_env(listen: &str) -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        // An unusable setting admits no proxy rather than falling back to the default one.
        let proxy_uid = var("OVERLORD_PROXY_UID").map(|v| {
            v.trim().parse().unwrap_or_else(|_| {
                eprintln!("overlord: OVERLORD_PROXY_UID is not a uid; no proxy is admitted");
                u32::MAX
            })
        });
        Self {
            port: listen.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(0),
            own_uid: unsafe { libc::getuid() },
            proxy_uid,
            logins: parse_logins(&var("OVERLORD_ALLOWED_LOGINS").unwrap_or_default()),
        }
    }

    fn proxy_uid(&self) -> Option<u32> {
        // Looked up per request: tailscaled may start after the daemon.
        self.proxy_uid
            .or_else(|| std::fs::metadata(TAILSCALED_SOCKET).ok().map(|m| m.uid()))
    }

    fn classify(&self, client: Option<SocketAddr>) -> Peer {
        let Some(client) = client.filter(|c| cfg!(target_os = "linux") && c.ip().is_loopback()) else {
            return Peer::Unknown;
        };
        let table = if client.is_ipv4() {
            "/proc/net/tcp"
        } else {
            "/proc/net/tcp6"
        };
        let table = std::fs::read_to_string(table).unwrap_or_default();
        self.peer_of(owner(&table, client, self.port))
    }

    fn peer_of(&self, uid: Option<u32>) -> Peer {
        match uid {
            // The proxy first: where it runs as the daemon's user, its requests still name a login.
            Some(uid) if Some(uid) == self.proxy_uid() => Peer::Proxy,
            Some(uid) if uid == self.own_uid => Peer::Own,
            _ => Peer::Other,
        }
    }

    fn admits(&self, peer: &Peer, login: Option<&str>) -> Result<(), &'static str> {
        let listed = |login: &str| self.logins.contains(&login.to_ascii_lowercase());
        match (peer, login) {
            (Peer::Other, _) => Err("local user not allowed"),
            _ if self.logins.is_empty() => Ok(()),
            (Peer::Own, _) | (Peer::Unknown, None) => Ok(()),
            (_, Some(login)) if listed(login) => Ok(()),
            _ => Err("login not allowed"),
        }
    }

    /// A proxied request that began on this machine comes from some local user the
    /// proxy cannot tell apart, and carries the machine owner's login whoever sent it.
    fn local_through_proxy(&self, peer: &Peer, forwarded: Option<&str>) -> bool {
        match (peer, forwarded) {
            (Peer::Proxy, Some(forwarded)) => same_host(forwarded),
            (Peer::Proxy, None) => !self.logins.is_empty(),
            _ => false,
        }
    }

    /// Why a request from `client` is refused, given its `Tailscale-User-Login` and
    /// `X-Forwarded-For` headers.
    pub(super) fn refusal(
        &self,
        client: Option<SocketAddr>,
        login: Option<&str>,
        forwarded: Option<&str>,
    ) -> Option<&'static str> {
        let peer = self.classify(client);
        if self.local_through_proxy(&peer, forwarded) {
            return Some("local user not allowed");
        }
        self.admits(&peer, login).err()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str =
        "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1CDE 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1 1 0 0 0
   1: 0100007F:1CDE 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 2 1 0 0 0
   2: 0100007F:C350 0100007F:1CDE 01 00000000:00000000 00:00000000 00000000  1001        0 3 1 0 0 0
   3: 0100007F:C351 0100007F:1CDE 01 00000000:00000000 00:00000000 00000000     0        0 4 1 0 0 0
   4: 0100007F:C352 0100007F:0050 01 00000000:00000000 00:00000000 00000000  1000        0 5 1 0 0 0
   5: 0100007F:C353 0100007F:1CDE 01 00000000:00000000 00:00000000 00000000  1000        0 6 1 0 0 0
   6: 0100007F:C353 0200007F:1CDE 01 00000000:00000000 00:00000000 00000000  1002        0 7 1 0 0 0
";

    fn access(logins: &str) -> Access {
        Access {
            port: 7390,
            own_uid: 1000,
            proxy_uid: Some(0),
            logins: parse_logins(logins),
        }
    }

    #[test]
    fn socket_owner_is_the_uid_of_the_one_connection_to_our_port() {
        let client = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
        assert_eq!(owner(TABLE, client(50000), 7390), Some(1001));
        assert_eq!(owner(TABLE, client(50001), 7390), Some(0));
        assert_eq!(owner(TABLE, client(50002), 7390), None, "connected to another port");
        assert_eq!(owner(TABLE, client(50003), 7390), None, "two candidates are no answer");
        assert_eq!(owner(TABLE, client(50009), 7390), None);
        assert_eq!(owner("", client(50000), 7390), None);
        let v6 = "   0: 00000000000000000000000001000000:C350 00000000000000000000000001000000:1CDE 01 00000000:00000000 00:00000000 00000000  1001        0 8 1 0 0 0";
        assert_eq!(owner(v6, "[::1]:50000".parse().unwrap(), 7390), Some(1001));
    }

    #[test]
    fn other_local_users_are_refused() {
        let open = access("");
        assert_eq!(open.peer_of(Some(1000)), Peer::Own);
        assert_eq!(open.peer_of(Some(0)), Peer::Proxy);
        assert_eq!(open.peer_of(Some(1001)), Peer::Other);
        assert_eq!(
            open.peer_of(None),
            Peer::Other,
            "an unidentified loopback peer is refused"
        );
        assert_eq!(open.admits(&Peer::Other, None), Err("local user not allowed"));
        for peer in [Peer::Own, Peer::Proxy, Peer::Unknown] {
            assert_eq!(open.admits(&peer, None), Ok(()), "{peer:?}");
        }
    }

    #[test]
    fn configured_logins_bind_the_proxy_but_not_the_daemon_user() {
        let limited = access("Alice@Example.com, bob@example.com");
        assert_eq!(limited.admits(&Peer::Own, None), Ok(()));
        assert_eq!(limited.admits(&Peer::Proxy, Some("alice@example.com")), Ok(()));
        assert_eq!(limited.admits(&Peer::Proxy, Some("BOB@example.com")), Ok(()));
        assert_eq!(
            limited.admits(&Peer::Proxy, Some("eve@example.com")),
            Err("login not allowed")
        );
        assert_eq!(limited.admits(&Peer::Proxy, None), Err("login not allowed"));
        assert_eq!(
            limited.admits(&Peer::Unknown, Some("eve@example.com")),
            Err("login not allowed")
        );
        assert_eq!(limited.admits(&Peer::Unknown, None), Ok(()));
        assert_eq!(
            limited.admits(&Peer::Other, Some("alice@example.com")),
            Err("local user not allowed")
        );
    }

    #[test]
    fn a_proxy_running_as_the_daemon_user_is_still_the_proxy() {
        let same = Access {
            proxy_uid: Some(1000),
            ..access("alice@example.com")
        };
        assert_eq!(same.peer_of(Some(1000)), Peer::Proxy);
    }

    #[test]
    fn a_proxied_request_that_began_on_this_machine_is_a_local_user() {
        assert!(same_host("127.0.0.1"));
        assert!(same_host("192.0.2.7, ::1"), "the proxy's own entry is the last one");
        assert!(
            !same_host("192.0.2.7"),
            "an address of another machine cannot be bound here"
        );
        assert!(!same_host("127.0.0.1, 192.0.2.7"));
        assert!(!same_host("") && !same_host("somewhere"));
    }

    #[test]
    fn only_the_proxy_can_forward_for_a_local_user() {
        let (open, limited) = (access(""), access("alice@example.com"));
        for access in [&open, &limited] {
            assert!(access.local_through_proxy(&Peer::Proxy, Some("127.0.0.1")));
            assert!(!access.local_through_proxy(&Peer::Proxy, Some("192.0.2.7")));
            assert!(!access.local_through_proxy(&Peer::Own, Some("127.0.0.1")));
            assert!(!access.local_through_proxy(&Peer::Unknown, None));
        }
        assert!(
            limited.local_through_proxy(&Peer::Proxy, None),
            "an allowlist needs the origin"
        );
        assert!(!open.local_through_proxy(&Peer::Proxy, None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_real_loopback_connection_from_this_process_is_its_own() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let me = Access {
            port,
            own_uid: unsafe { libc::getuid() },
            proxy_uid: Some(u32::MAX),
            logins: Vec::new(),
        };
        assert_eq!(me.classify(stream.local_addr().ok()), Peer::Own);
        assert_eq!(me.refusal(stream.local_addr().ok(), None, None), None);
        let stranger = Access {
            own_uid: u32::MAX - 1,
            ..me
        };
        assert_eq!(
            stranger.refusal(stream.local_addr().ok(), None, None),
            Some("local user not allowed")
        );
        assert_eq!(stranger.classify(Some("192.0.2.1:9".parse().unwrap())), Peer::Unknown);
    }
}
