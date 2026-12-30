//! Only static bundled file decoding; no engine/runtime initialization,
//! profile parsing, networking, path selection or file installation.
//! Java caller owns the private pending file and APK asset descriptors.
use jni::{
    objects::{JObject, JString},
    sys::{jint, jlong},
    JNIEnv,
};
use lxseek_geo_codec::{decode_exact, SeedSpec};
use std::{
    fs::File,
    io::{self, Read, Seek},
    os::{
        fd::{FromRawFd, RawFd},
        unix::fs::{FileExt, MetadataExt},
    },
};

fn duplicate(fd: RawFd) -> io::Result<File> {
    if fd < 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid fd"));
    }
    // fcntl validates the raw descriptor and creates an independently
    // owned close-on-exec duplicate. Caller keeps its original open for
    // this synchronous call. Never construct ownership from the borrowed fd.
    let copied = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if copied < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: positive result is a new descriptor owned solely here.
    Ok(unsafe { File::from_raw_fd(copied) })
}
struct AssetRange {
    file: File,
    position: u64,
    end: u64,
}
impl Read for AssetRange {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let max = buf.len().min((self.end - self.position) as usize);
        if max == 0 {
            return Ok(0);
        }
        let read = self.file.read_at(&mut buf[..max], self.position)?;
        if read == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "asset range"));
        }
        self.position += read as u64;
        Ok(read)
    }
}
fn sha(env: &mut JNIEnv<'_>, value: JString<'_>) -> Option<[u8; 32]> {
    // Bound JVM string length before JNI materializes its UTF bytes.
    if env
        .call_method(&value, "length", "()I", &[])
        .ok()?
        .i()
        .ok()?
        != 64
    {
        return None;
    }
    let raw: String = env.get_string(&value).ok()?.into();
    if raw.len() != 64
        || !raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut out = [0; 32];
    for (i, v) in out.iter_mut().enumerate() {
        *v = u8::from_str_radix(&raw[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
fn decode(input: RawFd, output: RawFd, offset: jlong, spec: SeedSpec) -> Option<()> {
    let offset = u64::try_from(offset).ok()?;
    let end = offset.checked_add(spec.compressed_len)?;
    // AssetFileDescriptor can represent an exact stored span inside a
    // whole APK. Never read preceding/following bytes or alter its offset.
    let input = duplicate(input).ok()?;
    let input_meta = input.metadata().ok()?;
    if !input_meta.is_file() || end > input_meta.len() {
        return None;
    }
    let mut output = duplicate(output).ok()?;
    let before = output.metadata().ok()?;
    // Only the caller's freshly created private staging file, not the
    // source asset, active database, existing nonempty file, or device.
    if !before.is_file()
        || before.len() != 0
        || output.stream_position().ok()? != 0
        || (before.dev(), before.ino()) == (input_meta.dev(), input_meta.ino())
    {
        return None;
    }
    let got = decode_exact(
        AssetRange {
            file: input,
            position: offset,
            end,
        },
        &mut output,
        spec,
    )
    .ok()?;
    let after = output.metadata().ok()?;
    if got.compressed_bytes != spec.compressed_len
        || got.decoded_bytes != spec.decoded_len
        || after.len() != spec.decoded_len
        || output.stream_position().ok()? != spec.decoded_len
    {
        return None;
    }
    // Existing installer owns output fd.sync and atomic replacement. No
    // success until exact decoder completion incl epilogue and both hashes.
    Some(())
}

#[no_mangle]
pub extern "system" fn Java_io_github_madeye_meow_core_MeowCore_nativeDecodeGeoSeed(
    mut env: JNIEnv<'_>,
    _this: JObject<'_>,
    input: jint,
    output: jint,
    offset: jlong,
    encoded_bytes: jlong,
    encoded_sha: JString<'_>,
    raw_bytes: jlong,
    raw_sha: JString<'_>,
) -> jint {
    let run = || -> Option<()> {
        let spec = SeedSpec {
            compressed_len: u64::try_from(encoded_bytes).ok()?,
            compressed_sha256: sha(&mut env, encoded_sha)?,
            decoded_len: u64::try_from(raw_bytes).ok()?,
            decoded_sha256: sha(&mut env, raw_sha)?,
        };
        decode(input, output, offset, spec)
    };
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .ok()
        .flatten()
        .is_some()
    {
        0
    } else {
        -1
    }
}
