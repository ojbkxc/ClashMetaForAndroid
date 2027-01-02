//! Zero-dependency compile-time LZSS compressor for embedded text assets.
//! Format: 4-byte LE uncompressed length, then tokens:
//! - `tag < 128`: literal run of `(tag + 1)` raw bytes (`1..=128`).
//! - `tag >= 128`: back-reference of `len = (tag - 128) + 4` (`4..=131`) bytes
//!   at `dist = u16::from_le_bytes([b0, b1]) + 1` (`1..=65536`) bytes back.
use std::env;
use std::fs;
use std::path::Path;

const HASH_BITS: usize = 12;
const HASH_SIZE: usize = 1 << HASH_BITS;
const WINDOW_SIZE: usize = 65_536;
const WINDOW_MASK: usize = WINDOW_SIZE - 1;
const MIN_MATCH: usize = 4;
const MAX_MATCH: usize = 131;
const MAX_CHAIN: usize = 32;

fn hash4(data: &[u8], pos: usize) -> usize {
    let v = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    ((v.wrapping_mul(0x9E37_79B1)) >> (32 - HASH_BITS)) as usize
}

fn flush_literals(out: &mut Vec<u8>, lits: &mut Vec<u8>) {
    for chunk in lits.chunks(128) {
        out.push((chunk.len() - 1) as u8);
        out.extend_from_slice(chunk);
    }
    lits.clear();
}

fn compress(input: &[u8]) -> Vec<u8> {
    let len = input.len();
    let mut out = Vec::with_capacity(len / 2 + 16);
    let len_u32 = u32::try_from(len).expect("embedded asset exceeds u32::MAX");
    out.extend_from_slice(&len_u32.to_le_bytes());

    let mut head = vec![-1i32; HASH_SIZE];
    let mut prev = vec![-1i32; WINDOW_SIZE];
    let mut lits = Vec::with_capacity(128);
    let mut pos = 0usize;

    while pos < len {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if pos + MIN_MATCH <= len {
            let h = hash4(input, pos);
            let mut cur = head[h];
            let mut steps = 0usize;
            while cur >= 0 && steps < MAX_CHAIN {
                let cpos = cur as usize;
                let dist = pos - cpos;
                if dist == 0 || dist > WINDOW_SIZE {
                    break;
                }
                let max_len = (len - pos).min(MAX_MATCH);
                if max_len >= MIN_MATCH
                    && input[cpos] == input[pos]
                    && (best_len < MIN_MATCH || input[cpos + best_len] == input[pos + best_len])
                {
                    let mut mlen = 0usize;
                    while mlen < max_len && input[cpos + mlen] == input[pos + mlen] {
                        mlen += 1;
                    }
                    if mlen >= MIN_MATCH && mlen > best_len {
                        best_len = mlen;
                        best_dist = dist;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
                let next = prev[cpos & WINDOW_MASK];
                if next >= cur {
                    break;
                }
                cur = next;
                steps += 1;
            }
        }

        if best_len >= MIN_MATCH {
            flush_literals(&mut out, &mut lits);
            out.push(128u8 + (best_len - MIN_MATCH) as u8);
            let dist_enc = (best_dist - 1) as u16;
            out.extend_from_slice(&dist_enc.to_le_bytes());
            for p in pos..pos + best_len {
                if p + MIN_MATCH <= len {
                    let h = hash4(input, p);
                    prev[p & WINDOW_MASK] = head[h];
                    head[h] = p as i32;
                }
            }
            pos += best_len;
        } else {
            if pos + MIN_MATCH <= len {
                let h = hash4(input, pos);
                prev[pos & WINDOW_MASK] = head[h];
                head[h] = pos as i32;
            }
            lits.push(input[pos]);
            if lits.len() == 128 {
                flush_literals(&mut out, &mut lits);
            }
            pos += 1;
        }
    }
    flush_literals(&mut out, &mut lits);
    out
}

fn decompress_verify(input: &[u8]) -> Vec<u8> {
    assert!(input.len() >= 4, "truncated LZSS header");
    let expected = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    let mut out = Vec::with_capacity(expected);
    let mut i = 4usize;
    while i < input.len() {
        let tag = input[i];
        i += 1;
        if tag < 128 {
            let count = tag as usize + 1;
            out.extend_from_slice(&input[i..i + count]);
            i += count;
        } else {
            let mlen = (tag as usize - 128) + MIN_MATCH;
            let dist = u16::from_le_bytes([input[i], input[i + 1]]) as usize + 1;
            i += 2;
            let start = out.len() - dist;
            for j in 0..mlen {
                let b = out[start + j];
                out.push(b);
            }
        }
    }
    assert_eq!(out.len(), expected, "LZSS length mismatch");
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR missing");
    let out_root = Path::new(&out_dir);
    let assets = [
        ("ui/desktop.html", "desktop.html.lz"),
        ("ui/desktop.css", "desktop.css.lz"),
        ("../web-ui/styles.css", "web_ui.css.lz"),
        ("ui/desktop.js", "desktop.js.lz"),
        ("../web-ui/globe-atlas.mjs", "globe_atlas.mjs.lz"),
        ("../web-ui/globe-texture.mjs", "globe_texture.mjs.lz"),
        ("../web-ui/globe-model.mjs", "globe_model.mjs.lz"),
        ("../web-ui/globe-view.mjs", "globe_view.mjs.lz"),
        ("../rust-shared/region-model-v1.tsv", "region_model.tsv.lz"),
        ("../../v2board.properties", "v2board.properties.lz"),
    ];
    for (src, dst_name) in assets {
        println!("cargo:rerun-if-changed={src}");
        let raw = fs::read(src).unwrap_or_else(|e| panic!("failed to read {src}: {e}"));
        let compressed = compress(&raw);
        let check = decompress_verify(&compressed);
        assert_eq!(check, raw, "LZSS round-trip mismatch for {src}");
        fs::write(out_root.join(dst_name), &compressed)
            .unwrap_or_else(|e| panic!("failed to write {dst_name}: {e}"));
    }
}
