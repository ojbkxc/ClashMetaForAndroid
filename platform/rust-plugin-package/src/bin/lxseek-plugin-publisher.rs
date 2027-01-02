//! Explicit offline release-material preparation and detached verification.
//! No private key, signing, execution, network, installation or publication.
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("unsupported_platform");
    std::process::exit(4);
}
#[cfg(target_os = "linux")]
mod linux {
    use lxseek_rust_plugin_contract::{PluginId, PluginManifestV1};
    use lxseek_rust_plugin_package::*;
    use serde::Serialize;
    use sha2::{Digest as _, Sha256};
    use std::{
        ffi::{CString, OsStr},
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, OpenOptionsExt},
            },
        },
        path::Path,
    };
    const MAX_SOURCE: u64 = 64 * 1024 * 1024;
    const HELP: &str = "lxseek-plugin-publisher --source SOURCE_ID --signer SIGNER_ID --id PLUGIN_ID --public-key HEX64 --manifest-sha256 HEX64 COMMAND\n\
    Commands:\n  prepare ABS_MANIFEST ABS_PAYLOAD ABS_SOURCE_ARTIFACT ABS_MESSAGE_OUTPUT\n\
      assemble ABS_MANIFEST ABS_PAYLOAD ABS_SOURCE_ARTIFACT ABS_SIGNATURE ABS_LXWP_OUTPUT\n\
      verify ABS_LXWP ABS_SOURCE_ARTIFACT\n\
    Offline only. Explicit reviewed public key and manifest digest required; signature is 64 raw bytes.\n\
    Exit codes: 0 verified/prepared, 2 invalid input, 3 verification failed, 4 unavailable, 5 existing output, 6 uncertain output/receipt.\n";
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Failure {
        Invalid,
        Unverified,
        Unavailable,
        Exists,
        Uncertain,
    }
    impl Failure {
        const fn as_str(self) -> &'static str {
            match self {
                Self::Invalid => "invalid",
                Self::Unverified => "unverified",
                Self::Unavailable => "unavailable",
                Self::Exists => "exists",
                Self::Uncertain => "uncertain",
            }
        }
    }
    fn code(f: Failure) -> u8 {
        match f {
            Failure::Invalid => 2,
            Failure::Unverified => 3,
            Failure::Unavailable => 4,
            Failure::Exists => 5,
            Failure::Uncertain => 6,
        }
    }
    struct Context {
        trust: TrustStore,
        source: SourceId,
        signer: String,
        id: String,
        key_digest: Digest,
        manifest_digest: Digest,
        uid: u32,
    }
    enum Command<'a> {
        Prepare {
            manifest: &'a Path,
            payload: &'a Path,
            source: &'a Path,
            output: &'a Path,
        },
        Assemble {
            manifest: &'a Path,
            payload: &'a Path,
            source: &'a Path,
            signature: &'a Path,
            output: &'a Path,
        },
        Verify {
            pack: &'a Path,
            source: &'a Path,
        },
    }
    fn parse(a: &[String]) -> Result<(Context, Command<'_>), Failure> {
        if !(13..=16).contains(&a.len())
            || a[0] != "--source"
            || a[2] != "--signer"
            || a[4] != "--id"
            || a[6] != "--public-key"
            || a[8] != "--manifest-sha256"
        {
            return Err(Failure::Invalid);
        }
        let source = SourceId::new(&a[1]).map_err(|_| Failure::Invalid)?;
        PluginId::parse(&a[5]).map_err(|_| Failure::Invalid)?;
        // Exact raw 32-byte Ed25519 public key represented by 64 hex digits.
        let key = Digest::parse(&a[7]).ok_or(Failure::Invalid)?.bytes();
        let trust = TrustStore::new([(
            source.clone(),
            TrustedSource::new(&a[3], key, [a[5].clone()]).map_err(|_| Failure::Unverified)?,
        )])
        .map_err(|_| Failure::Unverified)?;
        let manifest_digest = Digest::parse(&a[9]).ok_or(Failure::Invalid)?;
        // SAFETY: POSIX UID getters neither mutate nor take pointers.
        let (uid, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
        if uid == 0 || uid != effective {
            return Err(Failure::Unavailable);
        }
        let c = Context {
            trust,
            source,
            signer: a[3].clone(),
            id: a[5].clone(),
            key_digest: Digest::of(&key),
            manifest_digest,
            uid,
        };
        let p = |i: usize| Path::new(&a[i]);
        if a[11..].iter().any(|v| !Path::new(v).is_absolute()) {
            return Err(Failure::Invalid);
        }
        let cmd = match (a[10].as_str(), a.len()) {
            ("prepare", 15) => Command::Prepare {
                manifest: p(11),
                payload: p(12),
                source: p(13),
                output: p(14),
            },
            ("assemble", 16) => Command::Assemble {
                manifest: p(11),
                payload: p(12),
                source: p(13),
                signature: p(14),
                output: p(15),
            },
            ("verify", 13) => Command::Verify {
                pack: p(11),
                source: p(12),
            },
            _ => return Err(Failure::Invalid),
        };
        Ok((c, cmd))
    }
    fn safe_ancestors(path: &Path, uid: u32) -> Result<(), Failure> {
        for d in path.ancestors() {
            let m = fs::symlink_metadata(d).map_err(|_| Failure::Invalid)?;
            if !m.is_dir()
                || (m.uid() != uid && m.uid() != 0)
                || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
            {
                return Err(Failure::Invalid);
            }
        }
        Ok(())
    }
    fn same(a: &fs::Metadata, b: &fs::Metadata) -> bool {
        a.dev() == b.dev()
            && a.ino() == b.ino()
            && a.len() == b.len()
            && a.uid() == b.uid()
            && a.mode() == b.mode()
            && a.nlink() == b.nlink()
            && a.mtime() == b.mtime()
            && a.mtime_nsec() == b.mtime_nsec()
            && a.ctime() == b.ctime()
            && a.ctime_nsec() == b.ctime_nsec()
    }
    fn input<T>(
        path: &Path,
        uid: u32,
        limit: u64,
        read: impl FnOnce(&mut File, u64) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        if !path.is_absolute() || path.canonicalize().map_err(|_| Failure::Invalid)? != path {
            return Err(Failure::Invalid);
        }
        safe_ancestors(path.parent().ok_or(Failure::Invalid)?, uid)?;
        let selected = fs::symlink_metadata(path).map_err(|_| Failure::Invalid)?;
        // Do not open device/FIFO/socket paths even with NONBLOCK.
        if !selected.is_file() {
            return Err(Failure::Invalid);
        }
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| Failure::Unavailable)?;
        let before = file.metadata().map_err(|_| Failure::Unavailable)?;
        if !same(&selected, &before)
            || !before.is_file()
            || before.uid() != uid
            || before.nlink() != 1
            || before.mode() & 0o7022 != 0
            || before.len() == 0
            || before.len() > limit
        {
            return Err(Failure::Invalid);
        }
        let result = read(&mut file, before.len())?;
        let after = file.metadata().map_err(|_| Failure::Unavailable)?;
        if !same(&before, &after)
            || !same(
                &before,
                &fs::symlink_metadata(path).map_err(|_| Failure::Unverified)?,
            )
        {
            return Err(Failure::Unverified);
        }
        Ok(result)
    }
    fn bytes(path: &Path, uid: u32, limit: usize) -> Result<Vec<u8>, Failure> {
        input(path, uid, limit as u64, |f, n| {
            let mut out = Vec::with_capacity(n as usize);
            f.take(limit as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| Failure::Unavailable)?;
            if out.len() as u64 != n {
                return Err(Failure::Unverified);
            }
            Ok(out)
        })
    }
    fn source_hash(path: &Path, uid: u32) -> Result<[u8; 32], Failure> {
        input(path, uid, MAX_SOURCE, |f, n| {
            let mut h = Sha256::new();
            let mut total = 0u64;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let count = f.read(&mut buf).map_err(|_| Failure::Unavailable)?;
                if count == 0 {
                    break;
                }
                total = total.checked_add(count as u64).ok_or(Failure::Invalid)?;
                if total > n || total > MAX_SOURCE {
                    return Err(Failure::Unverified);
                }
                h.update(&buf[..count]);
            }
            if total != n {
                return Err(Failure::Unverified);
            }
            Ok(h.finalize().into())
        })
    }
    fn review(
        c: &Context,
        manifest_bytes: &[u8],
        payload: &[u8],
        source: &Path,
    ) -> Result<PluginManifestV1, Failure> {
        let m =
            PluginManifestV1::decode_canonical(manifest_bytes).map_err(|_| Failure::Unverified)?;
        if Digest::of(manifest_bytes) != c.manifest_digest
            || m.id().as_str() != c.id
            || m.signer_id().as_str() != c.signer
            || m.payload_bytes() as usize != payload.len()
            || m.payload_sha256().bytes() != Digest::of(payload).bytes()
            || m.source_sha256().bytes() != source_hash(source, c.uid)?
        {
            return Err(Failure::Unverified);
        }
        Ok(m)
    }
    fn cstring(s: &OsStr) -> Result<CString, Failure> {
        CString::new(s.as_bytes()).map_err(|_| Failure::Invalid)
    }
    // Only our create_new staging file may be unlinked. No cleanup of caller
    // files, no overwriting an existing destination and no cross-device copy.
    struct Staged<'a> {
        dir: &'a File,
        name: CString,
        exists: bool,
    }
    impl Drop for Staged<'_> {
        fn drop(&mut self) {
            if self.exists {
                // SAFETY: anchor is a live directory FD, name one safe component,
                // the file was exclusively created by this invocation.
                unsafe {
                    libc::unlinkat(self.dir.as_raw_fd(), self.name.as_ptr(), 0);
                }
            }
        }
    }
    fn same_directory(a: &fs::Metadata, b: &fs::Metadata) -> bool {
        b.is_dir()
            && a.dev() == b.dev()
            && a.ino() == b.ino()
            && a.uid() == b.uid()
            && a.mode() == b.mode()
    }
    fn write_new(c: &Context, path: &Path, data: &[u8]) -> Result<(), Failure> {
        write_new_inner(
            c,
            path,
            data,
            #[cfg(test)]
            || {},
        )
    }
    fn write_new_inner(
        c: &Context,
        path: &Path,
        data: &[u8],
        #[cfg(test)] after_readback: impl FnOnce(),
    ) -> Result<(), Failure> {
        let parent = path.parent().ok_or(Failure::Invalid)?;
        let target = path.file_name().ok_or(Failure::Invalid)?;
        if !path.is_absolute()
            || parent.canonicalize().map_err(|_| Failure::Invalid)? != parent
            || target.as_bytes().len() > 200
            || target.as_bytes().starts_with(b".")
            || target
                .as_bytes()
                .iter()
                .any(|b| !b.is_ascii_alphanumeric() && !b"._-".contains(b))
        {
            return Err(Failure::Invalid);
        }
        safe_ancestors(parent, c.uid)?;
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(parent)
            .map_err(|_| Failure::Unavailable)?;
        let d = dir.metadata().map_err(|_| Failure::Unavailable)?;
        if !d.is_dir()
            || d.uid() != c.uid
            || d.mode() & 0o7777 != 0o700
            || !same_directory(
                &d,
                &fs::symlink_metadata(parent).map_err(|_| Failure::Invalid)?,
            )
        {
            return Err(Failure::Invalid);
        }
        let dest = cstring(target)?;
        // Unique bounded no-overwrite staging, independently anchored to the
        // checked private output directory. No user paths fed to shell.
        let prefix = format!(
            ".publisher-{}-{}",
            std::process::id(),
            Digest::of(data).hex()
        );
        let (fd, name) = (0..32)
            .find_map(|i| {
                let name = CString::new(format!("{prefix}-{i}.tmp")).ok()?;
                // SAFETY: anchored directory and NUL-terminated bounded filename.
                let fd = unsafe {
                    libc::openat(
                        dir.as_raw_fd(),
                        name.as_ptr(),
                        libc::O_CREAT
                            | libc::O_EXCL
                            | libc::O_NOFOLLOW
                            | libc::O_CLOEXEC
                            | libc::O_RDWR,
                        0o600,
                    )
                };
                (fd >= 0).then_some((fd, name))
            })
            .ok_or(Failure::Unavailable)?;
        let mut stage = Staged {
            dir: &dir,
            name,
            exists: true,
        };
        // SAFETY: openat returned newly owned live FD.
        let mut f = unsafe { File::from_raw_fd(fd) };
        // SAFETY: live descriptor; mode gives owner read/write only, even
        // if the invoking user's umask stripped owner bits.
        if unsafe { libc::fchmod(f.as_raw_fd(), 0o600) } != 0 {
            return Err(Failure::Unavailable);
        }
        f.write_all(data)
            .and_then(|_| f.sync_all())
            .map_err(|_| Failure::Unavailable)?;
        use std::io::Seek;
        f.rewind().map_err(|_| Failure::Unavailable)?;
        let mut actual = Vec::with_capacity(data.len());
        (&mut f)
            .take(data.len() as u64 + 1)
            .read_to_end(&mut actual)
            .map_err(|_| Failure::Unavailable)?;
        if actual != data {
            return Err(Failure::Unverified);
        }
        let before = f.metadata().map_err(|_| Failure::Unavailable)?;
        // Atomic Linux no-replace rename; no fallback to overwrite.
        // SAFETY: both bounded file names in the same live checked directory.
        let r = unsafe {
            libc::renameat2(
                dir.as_raw_fd(),
                stage.name.as_ptr(),
                dir.as_raw_fd(),
                dest.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if r != 0 {
            return Err(
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::AlreadyExists {
                    Failure::Exists
                } else {
                    Failure::Unavailable
                },
            );
        }
        stage.exists = false;
        // Any failure after visibility is uncertain, never an ordinary retry
        // or destructive cleanup of the newly visible result.
        dir.sync_all().map_err(|_| Failure::Uncertain)?;
        // SAFETY: open only exact final basename anchored to checked directory.
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                dest.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(Failure::Uncertain);
        }
        let mut file = unsafe { File::from_raw_fd(fd) };
        let m = file.metadata().map_err(|_| Failure::Uncertain)?;
        if !m.is_file()
            || m.uid() != c.uid
            || m.mode() & 0o7777 != 0o600
            || m.nlink() != 1
            || m.ino() != before.ino()
            || m.dev() != before.dev()
            || m.len() != data.len() as u64
        {
            return Err(Failure::Uncertain);
        }
        actual.clear();
        (&mut file)
            .take(data.len() as u64 + 1)
            .read_to_end(&mut actual)
            .map_err(|_| Failure::Uncertain)?;
        if actual != data || !same(&m, &file.metadata().map_err(|_| Failure::Uncertain)?) {
            return Err(Failure::Uncertain);
        }
        // A successful anchored rename/readback alone does not prove that
        // the caller-visible pathname still names the same directory/file.
        // The synthetic hook exists only in the unit-test binary.
        #[cfg(test)]
        after_readback();
        if parent.canonicalize().map_err(|_| Failure::Uncertain)? != parent
            || safe_ancestors(parent, c.uid).is_err()
            || !same_directory(
                &d,
                &fs::symlink_metadata(parent).map_err(|_| Failure::Uncertain)?,
            )
            || !same(
                &m,
                &fs::symlink_metadata(path).map_err(|_| Failure::Uncertain)?,
            )
            || !same_directory(
                &d,
                &fs::symlink_metadata(parent).map_err(|_| Failure::Uncertain)?,
            )
        {
            // Do not delete or move either the actual original output or a
            // replacement: report an uncertain result and preserve both.
            return Err(Failure::Uncertain);
        }
        Ok(())
    }
    #[derive(Serialize)]
    struct Receipt<'a> {
        operation: &'static str,
        source_id: &'a str,
        id: &'a str,
        version: &'a str,
        kind: lxseek_rust_plugin_contract::PluginKind,
        abi: lxseek_rust_plugin_contract::PluginAbi,
        signer_id: &'a str,
        signer_key_sha256: String,
        manifest_sha256: String,
        source_sha256: &'a str,
        license: &'a str,
        payload_sha256: &'a str,
        payload_bytes: u32,
        output_sha256: String,
        output_bytes: usize,
        signature_verified: bool,
        published: bool,
        execution_verified: bool,
    }
    fn emit(
        c: &Context,
        m: &PluginManifestV1,
        operation: &'static str,
        output: &[u8],
        signed: bool,
        written: bool,
    ) -> Result<(), Failure> {
        let r = Receipt {
            operation,
            source_id: c.source.as_str(),
            id: m.id().as_str(),
            version: m.version().as_str(),
            kind: m.kind(),
            abi: m.abi(),
            signer_id: m.signer_id().as_str(),
            signer_key_sha256: c.key_digest.hex(),
            manifest_sha256: c.manifest_digest.hex(),
            source_sha256: m.source_sha256().as_str(),
            license: m.license().as_str(),
            payload_sha256: m.payload_sha256().as_str(),
            payload_bytes: m.payload_bytes(),
            output_sha256: Digest::of(output).hex(),
            output_bytes: output.len(),
            signature_verified: signed,
            published: false,
            execution_verified: false,
        };
        let failure = if written {
            Failure::Uncertain
        } else {
            Failure::Unavailable
        };
        let encoded = serde_json::to_vec(&r).map_err(|_| failure)?;
        let mut out = std::io::stdout().lock();
        out.write_all(&encoded)
            .and_then(|_| out.write_all(b"\n"))
            .and_then(|_| out.flush())
            .map_err(|_| failure)
    }
    fn run(c: Context, cmd: Command<'_>) -> Result<(), Failure> {
        match cmd {
            Command::Prepare {
                manifest,
                payload,
                source,
                output,
            } => {
                let mb = bytes(manifest, c.uid, MAX_MANIFEST)?;
                let pb = bytes(payload, c.uid, MAX_PAYLOAD)?;
                let checked = review(&c, &mb, &pb, source)?;
                let msg = manifest_signing_message(&mb).map_err(|_| Failure::Unverified)?;
                write_new(&c, output, &msg)?;
                emit(&c, &checked, "prepared", &msg, false, true)
            }
            Command::Assemble {
                manifest,
                payload,
                source,
                signature,
                output,
            } => {
                let mb = bytes(manifest, c.uid, MAX_MANIFEST)?;
                let pb = bytes(payload, c.uid, MAX_PAYLOAD)?;
                let checked = review(&c, &mb, &pb, source)?;
                let sig: [u8; 64] = bytes(signature, c.uid, 64)?
                    .try_into()
                    .map_err(|_| Failure::Invalid)?;
                let pack = assemble_verified(&c.trust, &c.source, &mb, &pb, sig)
                    .map_err(|_| Failure::Unverified)?;
                // Actual exact final frame is verified by the same installer trust authority.
                let proof = c
                    .trust
                    .verify(&c.source, &pack)
                    .map_err(|_| Failure::Unverified)?;
                if proof.manifest_digest() != c.manifest_digest
                    || proof.signer_key_digest() != c.key_digest
                {
                    return Err(Failure::Unverified);
                }
                write_new(&c, output, &pack)?;
                emit(&c, &checked, "assembled", &pack, true, true)
            }
            Command::Verify { pack, source } => {
                let p = bytes(pack, c.uid, MAX_PACK)?;
                let proof = c
                    .trust
                    .verify(&c.source, &p)
                    .map_err(|_| Failure::Unverified)?;
                let checked = review(&c, proof.manifest_bytes(), proof.payload(), source)?;
                if proof.signer_key_digest() != c.key_digest {
                    return Err(Failure::Unverified);
                }
                emit(&c, &checked, "verified", &p, true, false)
            }
        }
    }
    pub fn main() -> u8 {
        let args = std::env::args_os()
            .skip(1)
            .map(|s| s.into_string().map_err(|_| Failure::Invalid))
            .collect::<Result<Vec<_>, _>>();
        if args.as_ref().is_ok_and(|v| v.as_slice() == ["--help"]) {
            print!("{HELP}");
            return 0;
        }
        match args
            .as_ref()
            .map_err(|&e| e)
            .and_then(|a| parse(a))
            .and_then(|(c, cmd)| run(c, cmd))
        {
            Ok(()) => 0,
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "plugin_publisher: \"{}\"", e.as_str());
                code(e)
            }
        }
    }

    #[cfg(test)]
    mod path_race_tests {
        use super::*;
        use std::{
            os::unix::fs::PermissionsExt,
            path::PathBuf,
            sync::atomic::{AtomicUsize, Ordering},
        };
        struct Root(PathBuf);
        impl Root {
            fn new() -> Self {
                static NEXT: AtomicUsize = AtomicUsize::new(0);
                let p = loop {
                    let p = std::env::temp_dir().join(format!(
                        "publisher-visible-{}-{}",
                        std::process::id(),
                        NEXT.fetch_add(1, Ordering::Relaxed)
                    ));
                    match fs::create_dir(&p) {
                        Ok(()) => break p,
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                        Err(e) => panic!("fixture: {e}"),
                    }
                };
                fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
                Self(p.canonicalize().unwrap())
            }
            fn private_dir(&self, name: &str) -> PathBuf {
                let p = self.0.join(name);
                fs::create_dir(&p).unwrap();
                fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
                p
            }
        }
        impl Drop for Root {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.0).unwrap();
            }
        }
        fn context() -> Context {
            let uid = unsafe { libc::geteuid() };
            assert_ne!(uid, 0);
            Context {
                trust: TrustStore::default(),
                source: SourceId::new("fixture").unwrap(),
                id: "fixture.data".into(),
                signer: "fixture".into(),
                key_digest: Digest::of(b"fixture"),
                manifest_digest: Digest::of(b"fixture"),
                uid,
            }
        }
        #[test]
        fn exact_anchor_readback_is_not_success_after_directory_replaced() {
            let root = Root::new();
            let original = root.private_dir("visible");
            let moved = root.0.join("moved");
            let output = original.join("artifact.lxwp");
            let bytes = b"synthetic exact frame";
            let result = write_new_inner(&context(), &output, bytes, || {
                // Precisely after actual no-replace rename, fsync, and anchored
                // final bytes readback, but before caller-visible path check.
                fs::rename(&original, &moved).unwrap();
                root.private_dir("visible");
                fs::write(&output, bytes).unwrap(); // identical bytes, wrong directory.
                fs::set_permissions(&output, fs::Permissions::from_mode(0o600)).unwrap();
            });
            assert_eq!(result, Err(Failure::Uncertain));
            assert_eq!(fs::read(moved.join("artifact.lxwp")).unwrap(), bytes);
            assert_eq!(fs::read(output).unwrap(), bytes);
            assert_ne!(
                fs::metadata(moved).unwrap().ino(),
                fs::metadata(original).unwrap().ino()
            );
        }
        #[test]
        fn exact_anchor_readback_is_not_success_after_target_replaced() {
            let root = Root::new();
            let directory = root.private_dir("visible");
            let output = directory.join("artifact.lxwp");
            let saved = directory.join("saved.lxwp");
            let bytes = b"synthetic exact frame";
            let result = write_new_inner(&context(), &output, bytes, || {
                fs::rename(&output, &saved).unwrap();
                fs::write(&output, bytes).unwrap(); // identical bytes, wrong inode.
                fs::set_permissions(&output, fs::Permissions::from_mode(0o600)).unwrap();
            });
            assert_eq!(result, Err(Failure::Uncertain));
            assert_eq!(fs::read(&saved).unwrap(), bytes);
            assert_eq!(fs::read(&output).unwrap(), bytes);
            assert_ne!(
                fs::metadata(saved).unwrap().ino(),
                fs::metadata(output).unwrap().ino()
            );
        }
    }
}
#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(i32::from(linux::main()))
}
