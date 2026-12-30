//! Bounded streaming decoder for a signed APK's offline Geo seed assets.
//! Host fixture harness only; the production module belongs inside the
//! already-linked pinned Meow FFI. No installer, path, network or JNI here.
#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};
use std::{
    fmt,
    io::{self, BufRead, BufReader, Cursor, Read, Write},
};

pub const MAX_COMPRESSED_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_DECODED_BYTES: u64 = 32 * 1024 * 1024;
/// Standard zstd frame must require at most 16 MiB back-reference window.
/// Level 19 of the actual measured public assets fits this scale only
/// after the final recorded compression recipe/frame is qualified.
pub const MAX_WINDOW_LOG: u32 = 24;
const BUFFER: usize = 64 * 1024;
const MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SeedSpec {
    pub compressed_len: u64,
    pub compressed_sha256: [u8; 32],
    pub decoded_len: u64,
    pub decoded_sha256: [u8; 32],
}
impl fmt::Debug for SeedSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SeedSpec")
            .field("compressed_len", &self.compressed_len)
            .field("decoded_len", &self.decoded_len)
            .finish_non_exhaustive()
    }
}
impl SeedSpec {
    fn valid(self) -> bool {
        (4..=MAX_COMPRESSED_BYTES).contains(&self.compressed_len)
            && (1..=MAX_DECODED_BYTES).contains(&self.decoded_len)
            && self.compressed_sha256 != [0; 32]
            && self.decoded_sha256 != [0; 32]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidSpec,
    InvalidFrame,
    Bounds,
    Integrity,
    Input,
    Output,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSpec => "geo:seed:manifest",
            Self::InvalidFrame => "geo:seed:frame",
            Self::Bounds => "geo:seed:bounds",
            Self::Integrity => "geo:seed:integrity",
            Self::Input => "geo:seed:input",
            Self::Output => "geo:seed:storage",
        })
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub compressed_bytes: u64,
    pub decoded_bytes: u64,
}

/// Bound compressed source to exact declared length plus a one-byte EOF
/// sentinel. Count/hash all underlying input, not merely bytes consumed by
/// libzstd. Never allocate according to a frame-claimed content size.
struct BoundedInput<R> {
    inner: R,
    limit: u64,
    count: u64,
    sha: Sha256,
    source_failed: bool,
}
impl<R: Read> Read for BoundedInput<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min((self.limit - self.count) as usize);
        if n == 0 {
            return Ok(0);
        }
        let count = match self.inner.read(&mut buf[..n]) {
            Ok(count) if count <= n => count,
            Ok(_) => {
                self.source_failed = true;
                return Err(io::Error::new(io::ErrorKind::InvalidData, "geo:seed:input"));
            }
            Err(e) => {
                if e.kind() != io::ErrorKind::Interrupted {
                    self.source_failed = true;
                }
                return Err(e);
            }
        };
        self.count += count as u64;
        self.sha.update(&buf[..count]);
        Ok(count)
    }
}

/// Decode exactly one ordinary zstd frame, and prove both compressed and
/// uncompressed lengths and SHA256 against the *trusted packaged manifest*.
/// The host must pass the actual bounded asset stream, not externally
/// supplied expectations. `output` is exclusively the existing installer's
/// private temporary sink. On any Err, even if some bytes were written,
/// caller discards that sink; success still requires the existing flush/
/// fsync+same-filesystem rename under its cross-process Geo install lock.
/// Never write directly into an installed or user-imported database.
pub fn decode_exact<R: Read, W: Write>(
    reader: R,
    output: &mut W,
    spec: SeedSpec,
) -> Result<Decoded, Error> {
    if !spec.valid() {
        return Err(Error::InvalidSpec);
    }
    let mut source = BoundedInput {
        inner: reader,
        limit: spec.compressed_len + 1,
        count: 0,
        sha: Sha256::new(),
        source_failed: false,
    };
    let mut header = [0; 4];
    source.read_exact(&mut header).map_err(|_| {
        if source.source_failed {
            Error::Input
        } else {
            Error::InvalidFrame
        }
    })?;
    if header != MAGIC {
        return Err(Error::InvalidFrame);
    }
    // Replay the already-hashed magic from a fixed cursor. Only the
    // remainder is read/hashed from the underlying input wrapper.
    let buffered = BufReader::with_capacity(BUFFER, Cursor::new(header).chain(source));
    let mut decoder = zstd::stream::read::Decoder::with_buffer(buffered)
        .map_err(|_| Error::InvalidFrame)?
        .single_frame();
    decoder
        .window_log_max(MAX_WINDOW_LOG)
        .map_err(|_| Error::InvalidFrame)?;
    let mut decoded_len = 0u64;
    let mut decoded_sha = Sha256::new();
    let mut buf = vec![0; BUFFER];
    loop {
        let n = match decoder.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                return Err(if decoder.get_ref().get_ref().get_ref().1.source_failed {
                    Error::Input
                } else {
                    Error::InvalidFrame
                })
            }
        };
        if n == 0 {
            break;
        }
        decoded_len = decoded_len.checked_add(n as u64).ok_or(Error::Bounds)?;
        if decoded_len > spec.decoded_len {
            return Err(Error::Bounds);
        }
        decoded_sha.update(&buf[..n]);
        output.write_all(&buf[..n]).map_err(|_| Error::Output)?;
    }
    // zstd 0.14.6 finish() ignores epilogue errors. Explicit checked
    // finish_frame() plus into_inner() never silently accepts that case.
    if decoder.finish_frame().is_err() {
        return Err(if decoder.get_ref().get_ref().get_ref().1.source_failed {
            Error::Input
        } else {
            Error::InvalidFrame
        });
    }
    let mut buffered = decoder.into_inner();
    // single_frame() intentionally stops before concatenated/skippable
    // next frame or trailing garbage. No bytes whatsoever may remain.
    if !buffered.fill_buf().map_err(|_| Error::Input)?.is_empty() {
        return Err(Error::InvalidFrame);
    }
    let (_, sample) = buffered.into_inner().into_inner();
    let compressed_hash: [u8; 32] = sample.sha.finalize().into();
    let decoded_hash: [u8; 32] = decoded_sha.finalize().into();
    if sample.count != spec.compressed_len
        || decoded_len != spec.decoded_len
        || compressed_hash != spec.compressed_sha256
        || decoded_hash != spec.decoded_sha256
    {
        return Err(Error::Integrity);
    }
    output.flush().map_err(|_| Error::Output)?;
    Ok(Decoded {
        compressed_bytes: sample.count,
        decoded_bytes: decoded_len,
    })
}
