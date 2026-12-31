//! Local control credentials: fail closed on entropy or private staging errors.
#[cfg(unix)]
use std::path::Path;

pub(crate) fn secure_hex<const N: usize>(
    fill: impl FnOnce(&mut [u8]) -> Result<(), ()>,
) -> Result<String, &'static str> {
    let mut bytes = [0u8; N];
    fill(&mut bytes).map_err(|_| "secure random unavailable")?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(N * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    Ok(out)
}

#[cfg(unix)]
pub(crate) fn write_private_runtime(
    path: &Path,
    bytes: &[u8],
    suffix: &str,
) -> Result<(), &'static str> {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    const ERR: &str = "private runtime metadata write failed";
    if suffix.len() != 24 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ERR);
    }
    let parent = path.parent().ok_or(ERR)?;
    let dir = std::fs::symlink_metadata(parent).map_err(|_| ERR)?;
    if !dir.file_type().is_dir() || dir.mode() & 0o022 != 0 {
        return Err(ERR);
    }
    let tmp = path.with_extension(format!("tmp-{suffix}"));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| ERR)?;
    let result = (|| {
        let meta = file.metadata().map_err(|_| ERR)?;
        if !meta.is_file() || meta.uid() != dir.uid() || meta.mode() & 0o777 != 0o600 {
            return Err(ERR);
        }
        file.write_all(bytes).map_err(|_| ERR)?;
        file.sync_all().map_err(|_| ERR)?;
        drop(file);
        std::fs::rename(&tmp, path).map_err(|_| ERR)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_hex_exact_entropy_and_failure_no_fallback() {
        assert_eq!(
            secure_hex::<2>(|b| {
                b.copy_from_slice(&[0x00, 0xff]);
                Ok(())
            })
            .unwrap(),
            "00ff"
        );
        assert_eq!(
            secure_hex::<24>(|b| {
                b[0] = 42;
                Err(())
            }),
            Err("secure random unavailable")
        );
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::fs;
        use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicU64, Ordering};
        const SUFFIX: &str = "0123456789abcdef01234567";
        struct Home(PathBuf);

        impl Home {
            fn new() -> Self {
                static SEQ: AtomicU64 = AtomicU64::new(0);
                for _ in 0..32 {
                    let id = SEQ.fetch_add(1, Ordering::Relaxed);
                    let dir = std::env::temp_dir().join(format!(
                        "lxseek-runtime-security-{}-{id}",
                        std::process::id()
                    ));
                    match fs::DirBuilder::new().mode(0o700).create(&dir) {
                        Ok(()) => return Self(dir),
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                        Err(_) => panic!("could not create private test dir"),
                    }
                }
                panic!("no fresh test dir")
            }
            fn target(&self) -> PathBuf {
                self.0.join("runtime.json")
            }
        }
        impl Drop for Home {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        #[test]
        fn private_from_creation_and_replaces_legacy() {
            let home = Home::new();
            let p = home.target();
            write_private_runtime(&p, b"synthetic-first", SUFFIX).unwrap();
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
            write_private_runtime(&p, b"synthetic-second", SUFFIX).unwrap();
            assert_eq!(fs::read(&p).unwrap(), b"synthetic-second");
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(fs::read_dir(&home.0).unwrap().count(), 1);
        }

        #[test]
        fn refuses_unsafe_or_symlink_parent() {
            let home = Home::new();
            let p = home.target();
            for mode in [0o770, 0o777] {
                fs::set_permissions(&home.0, fs::Permissions::from_mode(mode)).unwrap();
                let result = write_private_runtime(&p, b"synthetic", SUFFIX);
                fs::set_permissions(&home.0, fs::Permissions::from_mode(0o700)).unwrap();
                assert!(result.is_err());
                assert!(!p.exists());
            }
            let real = home.0.join("real");
            fs::create_dir(&real).unwrap();
            let alias = home.0.join("alias");
            symlink(&real, &alias).unwrap();
            assert!(
                write_private_runtime(&alias.join("runtime.json"), b"synthetic", SUFFIX).is_err()
            );
            assert_eq!(fs::read_dir(real).unwrap().count(), 0);
        }

        #[test]
        fn collision_not_overwritten_and_failed_rename_own_temp_cleaned() {
            let home = Home::new();
            let p = home.target();
            let tmp = p.with_extension(format!("tmp-{SUFFIX}"));
            fs::write(&tmp, b"other-owned-fixture").unwrap();
            assert!(write_private_runtime(&p, b"synthetic", SUFFIX).is_err());
            assert_eq!(fs::read(&tmp).unwrap(), b"other-owned-fixture");
            assert!(!p.exists());
            fs::remove_file(&tmp).unwrap();
            fs::create_dir(&p).unwrap();
            assert!(write_private_runtime(&p, b"synthetic", SUFFIX).is_err());
            assert!(!tmp.exists());
            assert!(p.is_dir());
            assert!(write_private_runtime(
                &home.0.join("absent/runtime.json"),
                b"synthetic",
                SUFFIX
            )
            .is_err());
            assert!(write_private_runtime(&p, b"synthetic", "bad-suffix").is_err());
        }
    }
}
