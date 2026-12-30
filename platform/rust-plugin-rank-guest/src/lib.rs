//! Optional Core1V1 rank_hint guest. No host imports, authority, I/O or
//! allocation. Only consumes canonical bytes produced by RankHintInput::encode.
#![cfg_attr(target_arch = "wasm32", no_std)]

const MAX_ROWS: usize = 128;
const PAGE: usize = 65_536;
const OUTPUT_PREFIX: &[u8] = br#"{"version":1,"kind":"rank_hint","order":["#;
const OUTPUT_SUFFIX: &[u8] = b"]}";

#[derive(Clone, Copy)]
struct Row {
    id: u16,
    high: bool,
    low: u64,
}

const EMPTY: Row = Row {
    id: 0,
    high: false,
    low: 0,
};

struct Parser<'a> {
    rest: &'a [u8],
}
impl Parser<'_> {
    fn take(&mut self, expected: &[u8]) -> Option<()> {
        self.rest = self.rest.strip_prefix(expected)?;
        Some(())
    }

    fn decimal(&mut self) -> Option<u64> {
        let mut n = 0u64;
        let mut digits = 0usize;
        let first = *self.rest.first()?;
        while let Some((&b, rest)) = self.rest.split_first() {
            if !b.is_ascii_digit() {
                break;
            }
            if digits == 20 || (digits > 0 && first == b'0') {
                return None;
            }
            let digit = u64::from(b - b'0');
            // Explicit precheck avoids an overflowing multiply while preserving
            // all canonical u64 decimal values, including u64::MAX.
            if n > u64::MAX / 10 || (n == u64::MAX / 10 && digit > u64::MAX % 10) {
                return None;
            }
            n = n * 10 + digit;
            digits += 1;
            self.rest = rest;
        }
        (digits != 0).then_some(n)
    }

    fn row(&mut self) -> Option<Row> {
        self.take(br#"{"row":"#)?;
        let id = u16::try_from(self.decimal()?).ok()?;
        if id == 0 {
            return None;
        }
        self.take(br#","upload":""#)?;
        let upload = self.decimal()?;
        self.take(br#"","download":""#)?;
        let download = self.decimal()?;
        self.take(br#""}"#)?;
        let (low, high) = upload.overflowing_add(download);
        Some(Row { id, high, low })
    }
}

fn order_before(a: Row, b: Row) -> bool {
    (a.high, a.low) > (b.high, b.low) || ((a.high, a.low) == (b.high, b.low) && a.id < b.id)
}

// The strict comparator is a total order because IDs are unique. A worst-first
// heap places the worst row at the end on extraction, yielding best-first order.
// Iterative heapsort has O(n log n) worst-case fuel, no recursion or heap/aux
// allocation. With 128 rows the maximum heap depth is 7.
fn sift_worst(rows: &mut [Row], mut root: usize) {
    let row = rows[root];
    loop {
        let mut child = root * 2 + 1;
        if child >= rows.len() {
            break;
        }
        if child + 1 < rows.len() && order_before(rows[child], rows[child + 1]) {
            child += 1;
        }
        if !order_before(row, rows[child]) {
            break;
        }
        rows[root] = rows[child];
        root = child;
    }
    rows[root] = row;
}

fn sort_best_first(rows: &mut [Row]) {
    for root in (0..rows.len() / 2).rev() {
        sift_worst(rows, root);
    }
    for end in (1..rows.len()).rev() {
        rows.swap(0, end);
        sift_worst(&mut rows[..end], 0);
    }
}

fn append(out: &mut [u8], len: &mut usize, bytes: &[u8]) -> Option<()> {
    let end = len.checked_add(bytes.len())?;
    out.get_mut(*len..end)?.copy_from_slice(bytes);
    *len = end;
    Some(())
}

fn append_id(out: &mut [u8], len: &mut usize, mut id: u16) -> Option<()> {
    let mut digits = [0u8; 5];
    let mut pos = digits.len();
    loop {
        pos = pos.checked_sub(1)?;
        *digits.get_mut(pos)? = b'0' + (id % 10) as u8;
        id /= 10;
        if id == 0 {
            break;
        }
    }
    append(out, len, digits.get(pos..)?)
}

/// Rank by exact mathematical upload+download descending, then anonymous row
/// ID ascending. Carry+low preserves the full 65-bit total; no wrapping rank.
/// Reject noncanonical/unknown fields, duplicate IDs and >128 rows. No output
/// bytes are written unless the entire input and output capacity are valid.
pub fn transform(input: &[u8], output: &mut [u8]) -> Option<usize> {
    if input.is_empty() || input.len() > PAGE || output.is_empty() || output.len() > PAGE {
        return None;
    }
    let mut p = Parser { rest: input };
    p.take(br#"{"version":1,"kind":"rank_hint","rows":["#)?;
    let mut rows = [EMPTY; MAX_ROWS];
    // Full u16 ID domain, 8192 bytes fixed stack, O(1) duplicate test.
    // Together with rows and staging this stays within the 32KiB guest stack.
    let mut seen_ids = [0u64; 1024];
    let mut count = 0usize;
    loop {
        if count == MAX_ROWS {
            return None;
        }
        let row = p.row()?;
        let slot = &mut seen_ids[usize::from(row.id >> 6)];
        let bit = 1u64 << (row.id & 63);
        if *slot & bit != 0 {
            return None;
        }
        *slot |= bit;
        rows[count] = row;
        count += 1;
        if p.take(b",").is_none() {
            break;
        }
    }
    p.take(b"]}")?;
    if !p.rest.is_empty() {
        return None;
    }
    sort_best_first(&mut rows[..count]);
    let mut staged = [0u8; 1024];
    let mut len = 0usize;
    append(&mut staged, &mut len, OUTPUT_PREFIX)?;
    for (index, row) in rows[..count].iter().enumerate() {
        if index != 0 {
            append(&mut staged, &mut len, b",")?;
        }
        append_id(&mut staged, &mut len, row.id)?;
    }
    append(&mut staged, &mut len, OUTPUT_SUFFIX)?;
    output.get_mut(..len)?.copy_from_slice(&staged[..len]);
    Some(len)
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}

/// ABI boundary: host appends exactly two disjoint 64KiB pages above guest
/// initial stack/data. Reject ranges not at their exact starts. Host owns the
/// call and memory is not concurrently modified by another thread.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn lxseek_transform(
    input_ptr: i32,
    input_len: i32,
    output_ptr: i32,
    output_cap: i32,
) -> i32 {
    let Ok(input_ptr) = usize::try_from(input_ptr) else {
        return -1;
    };
    let Ok(input_len) = usize::try_from(input_len) else {
        return -1;
    };
    let Ok(output_ptr) = usize::try_from(output_ptr) else {
        return -1;
    };
    let Ok(output_cap) = usize::try_from(output_cap) else {
        return -1;
    };
    let pages = core::arch::wasm32::memory_size::<0>();
    if !(3..=8).contains(&pages)
        || !(1..=PAGE).contains(&input_len)
        || !(1..=PAGE).contains(&output_cap)
        || input_ptr != (pages - 2) * PAGE
        || output_ptr != (pages - 1) * PAGE
    {
        return -1;
    }
    // SAFETY: ABI supplies the two externally owned, initialized, distinct
    // linear memory pages, validated above. No guest memory growth, aliasing,
    // host callbacks or concurrent mutation occurs while these slices live.
    let input = unsafe { core::slice::from_raw_parts(input_ptr as *const u8, input_len) };
    let output = unsafe { core::slice::from_raw_parts_mut(output_ptr as *mut u8, output_cap) };
    transform(input, output).map_or(-1, |n| n as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(input: &str) -> String {
        let mut out = [0u8; 1024];
        let len = transform(input.as_bytes(), &mut out).unwrap();
        core::str::from_utf8(&out[..len]).unwrap().to_string()
    }

    #[test]
    fn exact_total_and_ties() {
        assert_eq!(
            run(
                r#"{"version":1,"kind":"rank_hint","rows":[{"row":2,"upload":"18446744073709551615","download":"18446744073709551615"},{"row":4,"upload":"2","download":"3"},{"row":1,"upload":"18446744073709551615","download":"1"},{"row":3,"upload":"5","download":"0"}]}"#
            ),
            r#"{"version":1,"kind":"rank_hint","order":[2,1,3,4]}"#,
        );
    }

    #[test]
    fn maximum_rows_reverse_and_zero() {
        let rows = (1..=128)
            .rev()
            .map(|id| format!(r#"{{"row":{id},"upload":"0","download":"0"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let expected = (1..=128)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            run(&format!(
                r#"{{"version":1,"kind":"rank_hint","rows":[{rows}]}}"#
            )),
            format!(r#"{{"version":1,"kind":"rank_hint","order":[{expected}]}}"#),
        );
    }

    #[test]
    fn maximum_rows_differential_against_u128_oracle() {
        // Fixed deterministic seed; not security RNG. Mix random wide counters,
        // equal totals, zeros and boundary IDs. Compare against native u128 sort.
        let mut seed = 0x243f_6a88_85a3_08d3u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..16u16 {
            let mut rows = Vec::new();
            for n in 0..128u16 {
                let id = if n == 0 { 65535 } else { n * 509 + case + 1 };
                let (up, down) = match case {
                    0 => (u64::from(n), 0),
                    1 => (u64::MAX, u64::MAX),
                    2 => (0, 0),
                    _ if n % 7 == 0 => (u64::MAX, 1),
                    _ if n % 5 == 0 => (next() >> 1, 0),
                    _ => (next(), next()),
                };
                rows.push((id, up, down));
            }
            // Shuffle deterministically in-place.
            for i in (1..rows.len()).rev() {
                let j = (next() % (i as u64 + 1)) as usize;
                rows.swap(i, j);
            }
            let encoded = rows
                .iter()
                .map(|(id, up, down)| {
                    format!(r#"{{"row":{id},"upload":"{up}","download":"{down}"}}"#)
                })
                .collect::<Vec<_>>()
                .join(",");
            rows.sort_by_key(|(id, up, down)| {
                (core::cmp::Reverse(u128::from(*up) + u128::from(*down)), *id)
            });
            let expected = rows
                .iter()
                .map(|(id, _, _)| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(
                run(&format!(
                    r#"{{"version":1,"kind":"rank_hint","rows":[{encoded}]}}"#
                )),
                format!(r#"{{"version":1,"kind":"rank_hint","order":[{expected}]}}"#),
            );
        }
    }

    #[test]
    fn duplicate_ids_across_bitmap_words_are_rejected() {
        let ids = [1, 63, 64, 65, 1023, 1024, 65535];
        for duplicate in ids {
            let rows = ids
                .into_iter()
                .chain([duplicate])
                .map(|id| format!(r#"{{"row":{id},"upload":"1","download":"0"}}"#))
                .collect::<Vec<_>>()
                .join(",");
            let mut output = [7; 1024];
            assert!(
                transform(
                    format!(r#"{{"version":1,"kind":"rank_hint","rows":[{rows}]}}"#).as_bytes(),
                    &mut output,
                )
                .is_none()
            );
            assert!(output.iter().all(|b| *b == 7));
        }
    }

    #[test]
    fn malformed_and_short_output_are_atomic() {
        let valid = r#"{"version":1,"kind":"rank_hint","rows":[{"row":65535,"upload":"0","download":"1"}]}"#;
        let mut out = [7u8; 1024];
        let bad = [
            valid.replace("65535", "0"),
            valid.replace("65535", "65536"),
            valid.replace(r#""0""#, r#""00""#),
            valid.replace(r#""0""#, r#""18446744073709551616""#),
            valid.replace(r#""0""#, r#""-1""#),
            valid.replace("rank_hint", "draft_mode"),
            valid.replace(",\"upload\"", ",\"extra\":0,\"upload\""),
            valid.replace(
                "]}",
                ",{\"row\":65535,\"upload\":\"0\",\"download\":\"0\"}]}",
            ),
            valid.replace(r#"{"row":65535,"upload":"0","download":"1"}"#, ""),
            format!("{valid} "),
        ];
        for input in bad {
            assert!(transform(input.as_bytes(), &mut out).is_none());
            assert!(out.iter().all(|b| *b == 7));
        }
        assert!(transform(valid.as_bytes(), &mut out[..4]).is_none());
        assert!(out.iter().all(|b| *b == 7));
        let too_many = (1..=129)
            .map(|id| format!(r#"{{"row":{id},"upload":"0","download":"0"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        assert!(
            transform(
                format!(r#"{{"version":1,"kind":"rank_hint","rows":[{too_many}]}}"#).as_bytes(),
                &mut out,
            )
            .is_none()
        );
    }
}
