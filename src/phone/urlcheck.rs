//! Address validation: only public internet addresses may be fetched for a phone.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

/// The parts of `urllib.parse.urlsplit` that matter here: (lowercase scheme, netloc).
pub fn split(url: &str) -> (String, String) {
    let cleaned: String = url.chars().filter(|c| !matches!(c, '\t' | '\r' | '\n')).collect();
    let mut scheme = String::new();
    let mut rest = cleaned.as_str();
    if let Some(i) = cleaned.find(':') {
        let head = &cleaned[..i];
        let mut chars = head.chars();
        if chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            scheme = head.to_ascii_lowercase();
            rest = &cleaned[i + 1..];
        }
    }
    let mut netloc = String::new();
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        netloc = after[..end].to_string();
    }
    (scheme, netloc)
}

/// `urlsplit(url).hostname`: lowercase host without userinfo, brackets and port.
fn hostname(netloc: &str) -> Option<String> {
    let hostport = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let host = if let Some(rest) = hostport.strip_prefix('[') {
        rest.split_once(']')?.0
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.is_empty() { None } else { Some(host.to_ascii_lowercase()) }
}

pub fn is_global_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0                                  // 0.0.0.0/8 (this network, unspecified)
        || a == 10
        || (a == 100 && (64..=127).contains(&b)) // CGNAT 100.64/10
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && c == 0)        // 192.0.0.0/24
        || (a == 192 && b == 0 && c == 2)        // documentation
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))    // benchmarking 198.18/15
        || (a == 198 && b == 51 && c == 100)     // documentation
        || (a == 203 && b == 0 && c == 113)      // documentation
        || a >= 224)                             // multicast 224/4, reserved 240/4, broadcast
}

pub fn is_global_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_global_v4(v4);
    }
    let s = ip.segments();
    if ip.is_unspecified() || ip.is_loopback() {
        return false;
    }
    // NAT64 64:ff9b::/96 embeds an IPv4 address; 64:ff9b:1::/48 is local-use
    if s[0] == 0x64 && s[1] == 0xff9b {
        if s[2..6] == [0, 0, 0, 0] {
            let v4 = Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
            return is_global_v4(v4);
        }
        return false;
    }
    if s[0..4] == [0, 0, 0, 0] && s[4] == 0 && s[5] == 0 {
        return false; // IPv4-compatible ::/96 and friends
    }
    if s[0] == 0x100 && s[1..4] == [0, 0, 0] {
        return false; // 100::/64 discard-only
    }
    if s[0] == 0x2001 && s[1] < 0x200 {
        // 2001::/23 is for protocol assignments (Teredo, benchmarking, ...) with few global exceptions
        let global = (s[1] == 1 && s[2..7] == [0, 0, 0, 0, 0] && (s[7] == 1 || s[7] == 2))
            || s[1] == 3
            || (s[1] == 4 && s[2] == 0x112)
            || (0x20..=0x2f).contains(&s[1])
            || (0x30..=0x3f).contains(&s[1]);
        return global;
    }
    if s[0] == 0x2001 && s[1] == 0xdb8 {
        return false; // documentation
    }
    if s[0] == 0x2002 {
        return false; // 6to4
    }
    if s[0] == 0x3fff && s[1] < 0x1000 {
        return false; // 3fff::/20 documentation
    }
    if (s[0] & 0xfe00) == 0xfc00 {
        return false; // unique local fc00::/7
    }
    if (s[0] & 0xffc0) == 0xfe80 {
        return false; // link-local fe80::/10
    }
    if (s[0] & 0xff00) == 0xff00 {
        return false; // multicast
    }
    true
}

pub fn is_global(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => is_global_v4(v),
        IpAddr::V6(v) => is_global_v6(v),
    }
}

/// False for addresses inside the home network, which a phone has no reason to fetch.
pub fn is_public_url(url: &str) -> bool {
    // "\" and "@" make different libraries disagree about which host an address names
    if url.contains('\\') {
        return false;
    }
    let (_, netloc) = split(url);
    if netloc.contains('@') {
        return false;
    }
    let Some(host) = hostname(&netloc) else { return false };
    let Ok(addresses) = (host.as_str(), 0u16).to_socket_addrs() else { return false };
    let mut any = false;
    for address in addresses {
        any = true;
        if !is_global(address.ip()) {
            return false;
        }
    }
    any
}
