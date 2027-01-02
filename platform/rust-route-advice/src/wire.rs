//! Separate typed v1 wire; not rank_hint, no IO or authority.
use super::{Exclusion, MAX_ROWS, ResultRow, ReviewedRow, recommend};
pub const INPUT_MAX: usize = 20 + 32 * MAX_ROWS;
pub const OUTPUT_MAX: usize = 12 + 6 * MAX_ROWS;
const I: &[u8; 8] = b"LXRAI001";
const O: &[u8; 8] = b"LXRAO001";
const EMPTY: ReviewedRow = ReviewedRow {
    id: 0,
    cohort: 0,
    fresh: false,
    target_available: None,
    attempts: 0,
    failures: 0,
    loss_ppm: None,
    jitter_ms: None,
    median_latency_ms: None,
};
fn u16at(s: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(s[i..i + 2].try_into().expect("fixed frame"))
}
fn u32at(s: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(s[i..i + 4].try_into().expect("fixed frame"))
}
fn u64at(s: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(s[i..i + 8].try_into().expect("fixed frame"))
}
pub struct Input {
    cohort: u64,
    rows: [ReviewedRow; MAX_ROWS],
    len: usize,
}
impl Input {
    pub fn cohort(&self) -> u64 {
        self.cohort
    }
    pub fn rows(&self) -> &[ReviewedRow] {
        &self.rows[..self.len]
    }
}
fn decode_shape(b: &[u8]) -> Option<Input> {
    if !(20..=INPUT_MAX).contains(&b.len()) || &b[..8] != I || b[18..20] != [0; 2] {
        return None;
    }
    let len = usize::from(u16at(b, 16));
    if len > MAX_ROWS || b.len() != 20 + 32 * len {
        return None;
    }
    let cohort = u64at(b, 8);
    let mut rows = [EMPTY; MAX_ROWS];
    for (i, r) in b[20..].chunks_exact(32).enumerate() {
        let fresh = match r[2] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let target_available = match r[3] {
            0 => None,
            1 => Some(false),
            2 => Some(true),
            _ => return None,
        };
        let mask = r[16];
        if mask & !7 != 0 || r[17..20] != [0; 3] {
            return None;
        }
        let optional = |bit: u8, at: usize| {
            let v = u32at(r, at);
            if mask & bit != 0 {
                Some(Some(v))
            } else if v == 0 {
                Some(None)
            } else {
                None
            }
        };
        rows[i] = ReviewedRow {
            id: u16at(r, 0),
            cohort: u64at(r, 8),
            fresh,
            target_available,
            attempts: u16at(r, 4),
            failures: u16at(r, 6),
            loss_ppm: optional(1, 20)?,
            jitter_ms: optional(2, 24)?,
            median_latency_ms: optional(4, 28)?,
        };
    }
    Some(Input { cohort, rows, len })
}
pub fn decode_input(b: &[u8]) -> Option<Input> {
    let decoded = decode_shape(b)?;
    recommend(decoded.cohort(), decoded.rows()).ok()?;
    Some(decoded)
}
/// Host encoding from reviewed input; unchanged destination on rejection.
pub fn encode_input(cohort: u64, rows: &[ReviewedRow], out: &mut [u8]) -> Option<usize> {
    recommend(cohort, rows).ok()?;
    let len = 20 + 32 * rows.len();
    let dst = out.get_mut(..len)?;
    dst.fill(0);
    dst[..8].copy_from_slice(I);
    dst[8..16].copy_from_slice(&cohort.to_le_bytes());
    dst[16..18].copy_from_slice(&(rows.len() as u16).to_le_bytes());
    for (r, d) in rows.iter().zip(dst[20..].chunks_exact_mut(32)) {
        d[..2].copy_from_slice(&r.id.to_le_bytes());
        d[2] = u8::from(r.fresh);
        d[3] = match r.target_available {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        d[4..6].copy_from_slice(&r.attempts.to_le_bytes());
        d[6..8].copy_from_slice(&r.failures.to_le_bytes());
        d[8..16].copy_from_slice(&r.cohort.to_le_bytes());
        for (bit, at, value) in [
            (1, 20, r.loss_ppm),
            (2, 24, r.jitter_ms),
            (4, 28, r.median_latency_ms),
        ] {
            if let Some(v) = value {
                d[16] |= bit;
                d[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    Some(len)
}
fn reason_code(r: Exclusion) -> u8 {
    match r {
        Exclusion::WrongContext => 1,
        Exclusion::Stale => 2,
        Exclusion::TargetUnknown => 3,
        Exclusion::TargetUnavailable => 4,
        Exclusion::InsufficientSamples => 5,
        Exclusion::IncompleteMetrics => 6,
    }
}
/// The original reviewed metrics stay with the host. Receipt only includes
/// classifications and tied leaders; no ability to fabricate a route mutation.
pub fn transform(input: &[u8], out: &mut [u8]) -> Option<usize> {
    let decoded = decode_shape(input)?;
    let advice = recommend(decoded.cohort(), decoded.rows()).ok()?;
    let len = 12 + 4 * advice.rows().len() + 2 * advice.leaders().len();
    let dst = out.get_mut(..len)?;
    dst.fill(0);
    dst[..8].copy_from_slice(O);
    dst[8..10].copy_from_slice(&(advice.rows().len() as u16).to_le_bytes());
    dst[10..12].copy_from_slice(&(advice.leaders().len() as u16).to_le_bytes());
    let mut at = 12;
    for &r in advice.rows() {
        let (id, code) = match r {
            ResultRow::Candidate { id, .. } => (id, 0),
            ResultRow::Excluded { id, reason } => (id, reason_code(reason)),
        };
        dst[at..at + 2].copy_from_slice(&id.to_le_bytes());
        dst[at + 2] = code;
        at += 4;
    }
    for &id in advice.leaders() {
        dst[at..at + 2].copy_from_slice(&id.to_le_bytes());
        at += 2;
    }
    Some(len)
}
pub fn verify_output(input: &[u8], output: &[u8]) -> bool {
    if output.len() > OUTPUT_MAX {
        return false;
    }
    let mut expected = [0; OUTPUT_MAX];
    transform(input, &mut expected).is_some_and(|n| output == &expected[..n])
}
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;
    fn hex(s: &str) -> Vec<u8> {
        s.as_bytes()
            .chunks_exact(2)
            .map(|c| u8::from_str_radix(core::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect()
    }
    const RAW: &str = "4c58524149303031070000000000000003000000010001020a000100070000000000000007000000000000000100000001000000020001020a00000007000000000000000700000000000000080000005a000000030001000a000000070000000000000000000000000000000000000000000000";
    const RESULT: &str = "4c5852414f303031030001000100000002000000030003000200";
    #[test]
    fn exact_independent_fixture() {
        let input = hex(RAW);
        let expected = hex(RESULT);
        let d = decode_input(&input).unwrap();
        assert_eq!(d.rows().len(), 3);
        assert_eq!(d.rows()[2].target_available, None);
        let mut encoded = [0; INPUT_MAX];
        let n = encode_input(d.cohort(), d.rows(), &mut encoded).unwrap();
        assert_eq!(&encoded[..n], input.as_slice());
        let mut output = [0; OUTPUT_MAX];
        let n = transform(&input, &mut output).unwrap();
        assert_eq!(&output[..n], expected.as_slice());
        assert!(verify_output(&input, &expected));
        for idx in [0, 10, 14, 20, 24] {
            let mut wrong = expected.clone();
            wrong[idx] ^= 1;
            assert!(!verify_output(&input, &wrong));
        }
    }
    #[test]
    fn malformed_and_short_output_atomic() {
        let input = hex(RAW);
        for (i, v) in [
            (0, 0),
            (18, 1),
            (20, 0),
            (22, 2),
            (23, 3),
            (26, 11),
            (36, 8),
            (37, 1),
            (104, 1),
            (112, 1),
        ] {
            let mut bad = input.clone();
            bad[i] = v;
            let mut out = [0x77; OUTPUT_MAX];
            assert!(transform(&bad, &mut out).is_none(), "offset {i}");
            assert!(out.iter().all(|&b| b == 0x77));
        }
        let mut trailing = input.clone();
        trailing.push(0);
        assert!(decode_input(&trailing).is_none());
        let mut out = [0x77; 12];
        assert!(transform(&input, &mut out).is_none());
        assert_eq!(out, [0x77; 12]);
    }
    #[test]
    fn exact_max_and_empty() {
        let d = decode_input(&hex(RAW)).unwrap();
        let rows = (1u16..=128)
            .map(|id| ReviewedRow { id, ..d.rows()[1] })
            .collect::<Vec<_>>();
        let mut raw = [0; INPUT_MAX];
        assert_eq!(encode_input(7, &rows, &mut raw), Some(INPUT_MAX));
        let mut out = [0; OUTPUT_MAX];
        assert_eq!(transform(&raw, &mut out), Some(OUTPUT_MAX));
        assert!(verify_output(&raw, &out));
        let n = encode_input(7, &[], &mut raw).unwrap();
        assert_eq!(n, 20);
        assert_eq!(transform(&raw[..n], &mut out), Some(12));
        assert_eq!(&out[..12], b"LXRAO001\0\0\0\0");
    }
}
