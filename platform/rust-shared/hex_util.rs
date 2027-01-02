//! Pure hex and constant-time comparison helpers shared across in-repo crates.
#![allow(dead_code)]

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn is_lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn decode_hex_32(s: &str) -> Option<[u8; 32]> {
    if !is_lower_hex(s, 64) {
        return None;
    }
    let mut out = [0u8; 32];
    let bytes = s.as_bytes();
    for (i, slot) in out.iter_mut().enumerate() {
        let nibble = |c: u8| {
            if c.is_ascii_digit() {
                c - b'0'
            } else {
                c - b'a' + 10
            }
        };
        *slot = (nibble(bytes[i * 2]) << 4) | nibble(bytes[i * 2 + 1]);
    }
    Some(out)
}

pub(crate) fn is_nonzero_lower_hex(value: &str, len: usize) -> bool {
    is_lower_hex(value, len) && value.bytes().any(|b| b != b'0')
}

pub(crate) fn random_nonzero_hex<const N: usize>(
    fill: impl FnOnce(&mut [u8]) -> bool,
) -> Option<String> {
    let mut bytes = [0u8; N];
    if !fill(&mut bytes) || bytes.iter().all(|&b| b == 0) {
        return None;
    }
    Some(hex_lower(&bytes))
}
