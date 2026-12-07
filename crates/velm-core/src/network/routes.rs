//! The IPv4 routing table, read to find the route traffic for the internet takes.

use crate::sys;

/// A public address the route to the internet is looked up for. Nothing is sent to it: it is
/// only a key into the Mac's own table, as `route get` uses one.
pub(super) const PUBLIC_PROBE: u32 = u32::from_be_bytes([8, 8, 8, 8]);

/// One IPv4 route that applies to every socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteEntry {
    pub destination: u32,
    pub prefix: u8,
    pub index: u16,
    pub gateway: Option<u32>,
    pub host: bool,
}

/// The IPv4 routing table (`NET_RT_DUMP`), without the routes scoped to one interface, which
/// only sockets bound to it use, and without the neighbours' link-layer entries.
pub fn routes() -> Vec<RouteEntry> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, libc::AF_INET, libc::NET_RT_DUMP, 0];
    // Room for a few routes added between the two calls.
    sys::sysctl::mib_bytes(&mut mib, 4096).map_or_else(Vec::new, |buffer| parse_routes(&buffer))
}

/// Reads routing messages: each a `struct rt_msghdr`, then the addresses its `rtm_addrs` names,
/// each padded to four bytes, an empty one taking four.
#[must_use]
pub fn parse_routes(buffer: &[u8]) -> Vec<RouteEntry> {
    const HEADER: usize = std::mem::size_of::<libc::rt_msghdr>();
    let mut out = Vec::new();
    let mut at = 0;
    while at + HEADER <= buffer.len() {
        let message = &buffer[at..];
        let length = u16::from_ne_bytes(sys::rd(message, 0)) as usize;
        if length < HEADER || at + length > buffer.len() {
            break;
        }
        at += length;
        let index = u16::from_ne_bytes(sys::rd(message, 4));
        let flags = i32::from_ne_bytes(sys::rd(message, 8));
        let present = i32::from_ne_bytes(sys::rd(message, 12));
        if flags & libc::RTF_UP == 0 || flags & (libc::RTF_IFSCOPE | libc::RTF_LLINFO) != 0 {
            continue;
        }
        let mut cursor = HEADER;
        let (mut destination, mut gateway, mut mask) = (None, None, None);
        for slot in 0..8 {
            if present & (1 << slot) == 0 {
                continue;
            }
            if cursor >= length {
                break;
            }
            let len = message[cursor] as usize;
            let address = &message[cursor..(cursor + len).min(length)];
            cursor += if len == 0 { 4 } else { (len + 3) & !3 };
            let inet = address.len() >= 8 && i32::from(address[1]) == libc::AF_INET;
            let v4 = || u32::from_be_bytes([address[4], address[5], address[6], address[7]]);
            match slot {
                0 if inet => destination = Some(v4()),
                1 if inet => gateway = Some(v4()),
                2 => {
                    // A mask is cut short after its last byte that isn't zero.
                    mask = Some(mask_prefix(address));
                }
                _ => {}
            }
        }
        let host = flags & libc::RTF_HOST != 0;
        if let Some(destination) = destination {
            out.push(RouteEntry { destination, prefix: if host { 32 } else { mask.unwrap_or(32) }, index, gateway, host });
        }
    }
    out
}

/// A mask's length from its sockaddr, which the kernel cuts short after its last byte that isn't
/// zero: an empty one is /0.
pub(super) fn mask_prefix(sockaddr: &[u8]) -> u8 {
    let mut bytes = [0u8; 4];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = sockaddr.get(4 + i).copied().unwrap_or(0);
    }
    u32::from_be_bytes(bytes).leading_ones() as u8
}

/// The most specific route covering `address`, as the kernel would choose it.
#[must_use]
pub fn best_route(routes: &[RouteEntry], address: u32) -> Option<&RouteEntry> {
    let mask = |prefix: u8| if prefix == 0 { 0 } else { u32::MAX << (32 - u32::from(prefix.min(32))) };
    routes.iter().filter(|r| address & mask(r.prefix) == r.destination & mask(r.prefix)).max_by_key(|r| r.prefix)
}

