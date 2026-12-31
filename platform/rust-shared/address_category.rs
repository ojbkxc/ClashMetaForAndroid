//! Pure address classification shared by destination-policy and desktop observation.
//! A candidate address is not proof of authorization, reachability or route.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressCategory {
    PublicCandidate,
    PrivateSelfHostedCandidate,
    BlockedSpecial,
}
pub(crate) fn mask4(bits: u8) -> u32 {
    if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    }
}
pub(crate) fn mask6(bits: u8) -> u128 {
    if bits == 0 {
        0
    } else {
        u128::MAX << (128 - bits)
    }
}
pub(crate) fn in4(addr: Ipv4Addr, net: Ipv4Addr, bits: u8) -> bool {
    u32::from(addr) & mask4(bits) == u32::from(net) & mask4(bits)
}
pub(crate) fn in6(addr: Ipv6Addr, net: Ipv6Addr, bits: u8) -> bool {
    u128::from(addr) & mask6(bits) == u128::from(net) & mask6(bits)
}

/// Conservative public-web candidate list, not a reachability claim: exclude
/// every special-use registry range (even globally reachable special anycast),
/// translation/tunnelling, multicast/reserved and known cloud service IPs.
/// Real host must also capture actual platform route/egress policy, never
/// assume an unlisted address is a safe public Internet destination.
pub fn address_category(ip: IpAddr) -> AddressCategory {
    use AddressCategory::*;
    match ip {
        IpAddr::V4(a) => {
            let v = Ipv4Addr::new;
            if a == v(168, 63, 129, 16) {
                return BlockedSpecial;
            } // Azure platform virtual address
            if [
                (v(10, 0, 0, 0), 8),
                (v(172, 16, 0, 0), 12),
                (v(192, 168, 0, 0), 16),
            ]
            .iter()
            .any(|(n, b)| in4(a, *n, *b))
            {
                return PrivateSelfHostedCandidate;
            }
            if [
                (v(0, 0, 0, 0), 8),
                (v(100, 64, 0, 0), 10),
                (v(127, 0, 0, 0), 8),
                (v(169, 254, 0, 0), 16),
                (v(192, 0, 0, 0), 24),
                (v(192, 0, 2, 0), 24),
                (v(192, 31, 196, 0), 24),
                (v(192, 52, 193, 0), 24),
                (v(192, 88, 99, 0), 24),
                (v(192, 175, 48, 0), 24),
                (v(198, 18, 0, 0), 15),
                (v(198, 51, 100, 0), 24),
                (v(203, 0, 113, 0), 24),
                (v(224, 0, 0, 0), 3),
            ]
            .iter()
            .any(|(n, b)| in4(a, *n, *b))
            {
                BlockedSpecial
            } else {
                PublicCandidate
            }
        }
        IpAddr::V6(a) => {
            let v = Ipv6Addr::new;
            if a == v(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254) {
                return BlockedSpecial;
            } // AWS IMDS IPv6
              // RFC4193 locally-assigned FD/8 only. FC/8 remains unavailable.
            if in6(a, v(0xfd00, 0, 0, 0, 0, 0, 0, 0), 8) {
                return PrivateSelfHostedCandidate;
            }
            if !in6(a, v(0x2000, 0, 0, 0, 0, 0, 0, 0), 3) {
                return BlockedSpecial;
            }
            if [
                (v(0x2001, 0, 0, 0, 0, 0, 0, 0), 23),
                (v(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32),
                (v(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
                (v(0x2620, 0x4f, 0x8000, 0, 0, 0, 0, 0), 48),
                (v(0x3fff, 0, 0, 0, 0, 0, 0, 0), 20),
            ]
            .iter()
            .any(|(n, b)| in6(a, *n, *b))
            {
                BlockedSpecial
            } else {
                PublicCandidate
            }
        }
    }
}
