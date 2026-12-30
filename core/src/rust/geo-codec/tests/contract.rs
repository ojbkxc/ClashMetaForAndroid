use lxseek_geo_codec::*;
use sha2::{Digest, Sha256};
use std::io::{self, Cursor, Read, Write};

fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn spec(compressed: &[u8], raw: &[u8]) -> SeedSpec {
    SeedSpec {
        compressed_len: compressed.len() as u64,
        compressed_sha256: digest(compressed),
        decoded_len: raw.len() as u64,
        decoded_sha256: digest(raw),
    }
}
fn encode(raw: &[u8], level: i32) -> Vec<u8> {
    let mut e = zstd::stream::write::Encoder::new(Vec::new(), level).unwrap();
    e.include_checksum(true).unwrap();
    e.set_pledged_src_size(Some(raw.len() as u64)).unwrap();
    e.write_all(raw).unwrap();
    e.finish().unwrap()
}
#[test]
fn exact_streaming_level19_same_input_and_output_digest_for_both_asset_scale_fixtures() {
    // Deliberately synthetic bytes of the measured public database sizes,
    // not actual asset bytes or an Android performance measurement.
    for size in [8_595_934usize, 4_399_553usize] {
        let raw: Vec<_> = (0..size).map(|i| ((i / 33) ^ (i / 4099)) as u8).collect();
        let compressed = encode(&raw, 19);
        let expected = spec(&compressed, &raw);
        for _ in 0..2 {
            let mut output = Vec::new();
            let receipt = decode_exact(Cursor::new(&compressed), &mut output, expected).unwrap();
            assert_eq!(
                receipt,
                Decoded {
                    compressed_bytes: compressed.len() as u64,
                    decoded_bytes: size as u64
                }
            );
            assert_eq!(digest(&output), expected.decoded_sha256);
            assert_eq!(output, raw);
        }
    }
}
struct Tiny<R>(R);
impl<R: Read> Read for Tiny<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(1);
        self.0.read(&mut buf[..n])
    }
}
#[test]
fn tiny_chunks_do_not_drop_prefix_or_double_hash() {
    let raw = b"fixture data with long repeated data";
    let zip = encode(raw, 5);
    let mut out = Vec::new();
    decode_exact(Tiny(Cursor::new(&zip)), &mut out, spec(&zip, raw)).unwrap();
    assert_eq!(out, raw);
}
#[test]
fn bad_magic_truncated_payload_or_epilogue_and_corrupt_checksum_are_never_success() {
    let raw = b"synthetic geo database".repeat(500);
    let zip = encode(&raw, 3);
    // Check short/truncated data with adjusted compressed SHA/length: actual
    // frame completeness has to be proven, not simply a matching bad manifest.
    for n in [0, 1, 3, zip.len() / 2, zip.len() - 1, zip.len() - 4] {
        let bad = &zip[..n];
        let mut out = Vec::new();
        assert!(decode_exact(Cursor::new(bad), &mut out, spec(bad, &raw)).is_err());
        assert!(out.len() <= raw.len());
    }
    let mut bad = zip.clone();
    bad[0] ^= 1;
    assert_eq!(
        decode_exact(Cursor::new(&bad), &mut Vec::new(), spec(&bad, &raw)),
        Err(Error::InvalidFrame)
    );
    let mut bad = zip;
    *bad.last_mut().unwrap() ^= 1;
    assert!(decode_exact(Cursor::new(&bad), &mut Vec::new(), spec(&bad, &raw)).is_err());
}
#[test]
fn concatenated_skippable_and_trailing_frames_rejected_even_with_matching_manifest() {
    let raw = b"fixture";
    let zip = encode(raw, 5);
    for suffix in [
        encode(b"", 5),
        encode(b"extra", 5),
        b"garbage".to_vec(),
        vec![0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0],
    ] {
        let both = [zip.as_slice(), &suffix].concat();
        let mut out = Vec::new();
        assert_eq!(
            decode_exact(Cursor::new(&both), &mut out, spec(&both, raw)),
            Err(Error::InvalidFrame)
        );
        assert!(out.len() <= raw.len());
        // Same correct manifest but extra actual bytes beyond compressed len.
        assert!(decode_exact(Cursor::new(&both), &mut Vec::new(), spec(&zip, raw)).is_err());
    }
    let skip = [&[0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0][..], &zip].concat();
    assert_eq!(
        decode_exact(Cursor::new(&skip), &mut Vec::new(), spec(&skip, raw)),
        Err(Error::InvalidFrame)
    );
}
#[test]
fn declared_size_cap_and_exact_both_digests_are_required() {
    let raw = vec![0u8; 512 * 1024];
    let zip = encode(&raw, 19);
    let expected = spec(&zip, &raw);
    let mut too_small = expected;
    too_small.decoded_len = 100;
    let mut out = Vec::new();
    assert_eq!(
        decode_exact(Cursor::new(&zip), &mut out, too_small),
        Err(Error::Bounds)
    );
    assert!(out.len() <= 100);
    let mut too_big = expected;
    too_big.decoded_len += 1;
    assert_eq!(
        decode_exact(Cursor::new(&zip), &mut Vec::new(), too_big),
        Err(Error::Integrity)
    );
    let mut wrong_raw = expected;
    wrong_raw.decoded_sha256[0] ^= 1;
    assert_eq!(
        decode_exact(Cursor::new(&zip), &mut Vec::new(), wrong_raw),
        Err(Error::Integrity)
    );
    let mut wrong_zip = expected;
    wrong_zip.compressed_sha256[0] ^= 1;
    assert_eq!(
        decode_exact(Cursor::new(&zip), &mut Vec::new(), wrong_zip),
        Err(Error::Integrity)
    );
    let mut wrong_len = expected;
    wrong_len.compressed_len += 1;
    assert_eq!(
        decode_exact(Cursor::new(&zip), &mut Vec::new(), wrong_len),
        Err(Error::Integrity)
    );
    for bad in [
        SeedSpec {
            decoded_len: MAX_DECODED_BYTES + 1,
            ..expected
        },
        SeedSpec {
            compressed_len: MAX_COMPRESSED_BYTES + 1,
            ..expected
        },
        SeedSpec {
            decoded_len: 0,
            ..expected
        },
        SeedSpec {
            compressed_sha256: [0; 32],
            ..expected
        },
    ] {
        let mut out = Vec::new();
        assert_eq!(
            decode_exact(MustNotRead, &mut out, bad),
            Err(Error::InvalidSpec)
        );
        assert!(out.is_empty());
    }
}
struct MustNotRead;
impl Read for MustNotRead {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("manifest rejected before input")
    }
}
struct Broken<R> {
    inner: R,
    remaining: usize,
}
impl<R: Read> Read for Broken<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Err(io::Error::other("private path/token fixture"));
        }
        let n = buf.len().min(self.remaining);
        let n = self.inner.read(&mut buf[..n])?;
        self.remaining -= n;
        Ok(n)
    }
}
struct Full {
    limit: usize,
    written: usize,
}
impl Write for Full {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.written == self.limit {
            return Err(io::Error::from_raw_os_error(28));
        }
        let n = buf.len().min(self.limit - self.written);
        self.written += n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct FlushFails(Vec<u8>);
impl Write for FlushFails {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::other("private flush path"))
    }
}
#[test]
fn input_error_disk_full_and_flush_failure_are_redacted_no_success_receipt() {
    let raw = b"synthetic table".repeat(10000);
    let zip = encode(&raw, 3);
    let expected = spec(&zip, &raw);
    let broken = Broken {
        inner: Cursor::new(&zip),
        remaining: zip.len() - 1,
    };
    assert_eq!(
        decode_exact(broken, &mut Vec::new(), expected),
        Err(Error::Input)
    );
    let broken = Broken {
        inner: Cursor::new(&zip),
        remaining: zip.len(),
    };
    // Even a complete-looking frame with failed EOF sentinel is not success.
    assert_eq!(
        decode_exact(broken, &mut Vec::new(), expected),
        Err(Error::Input)
    );
    let mut sink = Full {
        limit: 4096,
        written: 0,
    };
    assert_eq!(
        decode_exact(Cursor::new(&zip), &mut sink, expected),
        Err(Error::Output)
    );
    assert_eq!(sink.written, 4096);
    let mut sink = FlushFails(Vec::new());
    assert_eq!(
        decode_exact(Cursor::new(&zip), &mut sink, expected),
        Err(Error::Output)
    );
    assert_eq!(Error::Input.to_string(), "geo:seed:input");
    assert_eq!(Error::Output.to_string(), "geo:seed:storage");
}
#[test]
fn actual_explicit_window_over_cap_rejected() {
    let raw = b"synthetic repeated window data".repeat(10000);
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 19).unwrap();
    encoder.include_contentsize(false).unwrap();
    encoder.window_log(MAX_WINDOW_LOG + 1).unwrap();
    encoder.write_all(&raw).unwrap();
    let encoded = encoder.finish().unwrap();
    // Non-single-segment frame includes actual window descriptor as byte 5.
    assert_eq!(encoded[4] & 0x20, 0);
    assert!((encoded[5] >> 3) as u32 + 10 > MAX_WINDOW_LOG);
    let mut out = Vec::new();
    assert_eq!(
        decode_exact(Cursor::new(&encoded), &mut out, spec(&encoded, &raw)),
        Err(Error::InvalidFrame)
    );
    assert!(out.is_empty());
}
