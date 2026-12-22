//! Tailscale's address ranges.
//!
//! Tailscale gives each node one IPv4 address in the shared range
//! 100.64.0.0/10 and one IPv6 address in fd7a:115c:a1e0::/48. A household
//! listener serves only those, and the transport talks only to them, so the
//! household's calls never leave the tailnet.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

fn is_tailnet_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

fn is_tailnet_v6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    segments[0] == 0xfd7a && segments[1] == 0x115c && segments[2] == 0xa1e0
}

/// Whether `ip` lies in Tailscale's address ranges, an IPv4 address mapped
/// into IPv6 included.
pub fn is_tailnet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_tailnet_v4(ip),
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map_or_else(|| is_tailnet_v6(ip), is_tailnet_v4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PeerRule;

    #[test]
    fn only_tailnet_addresses_count_and_loopback_only_by_the_test_rule() {
        let cases = [
            ("100.64.0.1", true, true),
            ("100.127.255.254", true, true),
            ("100.100.77.2", true, true),
            ("100.63.255.255", false, false),
            ("100.128.0.1", false, false),
            ("192.168.1.2", false, false),
            ("fd7a:115c:a1e0::1", true, true),
            ("fd7a:115c:a1e1::1", false, false),
            ("::ffff:100.64.0.9", true, true),
            ("127.0.0.1", false, true),
            ("::1", false, true),
            ("::ffff:127.0.0.1", false, true),
            ("0.0.0.0", false, false),
        ];
        for (ip, tailnet, loopback_rule) in cases {
            let ip: IpAddr = ip.parse().unwrap();
            assert_eq!(is_tailnet(ip), tailnet, "{ip}");
            assert_eq!(PeerRule::Tailnet.allows(ip), tailnet, "{ip}");
            assert_eq!(
                PeerRule::TailnetOrLoopback.allows(ip),
                loopback_rule,
                "{ip}"
            );
        }
    }
}
