//! Synthetic provider rejection and future file-lifecycle fixture. No provider
//! I/O is wired into the importer, nor does this fixture start a data plane.
use rust_profile_import::{
    checked_native_tree, checked_runtime, normalize, normalize_primary_bytes, project_home_regions,
    ImportError, Origin,
};
use sha2::{Digest, Sha256};

const STATIC: &str = "mode: rule\nproxies:\n  - {name: leaf, type: http, server: 127.0.0.1, port: 8080}\nproxy-groups:\n  - {name: PROXY, type: select, proxies: [leaf]}\nrules: ['MATCH,PROXY']\n";

#[test]
fn provider_declarations_are_precise_and_never_read_or_stripped() {
    let cases = [
        "proxy-providers: {}\n",
        "rule-providers: {}\n",
        "proxy-providers: {fixture: {type: file, path: ./providers/fixture.yaml}}\n",
        "rule-providers: {fixture: {type: file, behavior: domain, path: ./providers/rule.yaml}}\n",
        "proxy-providers: {fixture: {type: http, url: 'https://fixture.invalid/nodes?token=synthetic'}}\n",
        "rule-providers: {fixture: {type: inline, behavior: domain, payload: [example.invalid]}}\n",
        "proxy-providers: false\n",
    ];
    for declaration in cases {
        let primary = format!("{declaration}{STATIC}");
        let bytes = primary.as_bytes();
        let digest = Sha256::digest(bytes);
        assert_eq!(
            checked_native_tree(bytes).err(),
            Some(ImportError::ProviderOptions)
        );
        assert_eq!(
            checked_runtime(bytes).err(),
            Some(ImportError::ProviderOptions)
        );
        assert_eq!(
            project_home_regions(bytes, |_| panic!("unsupported provider reached inventory")).err(),
            Some(ImportError::ProviderOptions)
        );
        for origin in [Origin::LocalFile, Origin::Fetched] {
            assert_eq!(
                normalize(bytes, origin).err(),
                Some(ImportError::ProviderOptions)
            );
            assert_eq!(
                normalize_primary_bytes(bytes, origin).err(),
                Some(ImportError::ProviderOptions)
            );
        }
        assert_eq!(Sha256::digest(bytes), digest);
    }
    assert_eq!(ImportError::ProviderOptions.code(), "provider_options");
}

#[test]
fn dangling_references_and_other_options_do_not_change_existing_rejections() {
    assert!(checked_runtime(STATIC.as_bytes()).is_ok());
    let group = STATIC.replace("proxies: [leaf]", "use: [missing]");
    assert_eq!(
        checked_runtime(group.as_bytes()).err(),
        Some(ImportError::Groups)
    );
    let rule = STATIC.replace("'MATCH,PROXY'", "'RULE-SET,missing,PROXY', 'MATCH,PROXY'");
    assert_eq!(
        checked_runtime(rule.as_bytes()).err(),
        Some(ImportError::Rules)
    );
    let unknown = format!("unknown-provider-option: true\n{STATIC}");
    assert_eq!(
        checked_runtime(unknown.as_bytes()).err(),
        Some(ImportError::ProfileOptions)
    );
}

mod file_lifecycle_fixture {
    //! Illustrates the future identity contract only. This is not a security
    //! primitive or a replacement for descriptor-based, no-follow acquisition.
    use super::*;
    use std::{
        fs,
        path::{Component, Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "cmfa-provider-fixture-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct Identity {
        source: String,
        primary_sha: String,
        relative: PathBuf,
        payload_sha: String,
        size: usize,
    }
    fn hash(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    // Only synthetic local fixture data; no writes or provider calls here.
    // Component and symlink checks are not race-free; a production implementation
    // must pin descriptors and verify bytes before staging/commit.
    fn snapshot(root: &Path, source: &str, primary: &[u8], path: &Path) -> Option<Identity> {
        let root = root.canonicalize().ok()?;
        let mut relative = PathBuf::new();
        for part in path.components() {
            match part {
                Component::CurDir if relative.as_os_str().is_empty() => {}
                Component::Normal(name) => {
                    relative.push(name);
                    if fs::symlink_metadata(root.join(&relative))
                        .ok()?
                        .file_type()
                        .is_symlink()
                    {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        if !relative.starts_with("providers") {
            return None;
        }
        let file = root.join(&relative);
        if !file.is_file() || !file.canonicalize().ok()?.starts_with(&root) {
            return None;
        }
        let payload = fs::read(file).ok()?;
        Some(Identity {
            source: source.into(),
            primary_sha: hash(primary),
            relative,
            payload_sha: hash(&payload),
            size: payload.len(),
        })
    }

    #[test]
    fn future_provider_snapshot_binds_source_primary_and_exact_payload_without_writing() {
        let sandbox = Sandbox::new();
        let imported = sandbox.0.join("imported/one");
        let runtime = sandbox.0.join("runtime/one");
        fs::create_dir_all(imported.join("providers")).unwrap();
        fs::create_dir_all(&runtime).unwrap();
        let src = include_bytes!("fixtures/legacy_go/native-provider.config");
        let primary = imported.join("config.yaml");
        fs::write(&primary, src).unwrap();
        let payload = b"proxies: [{name: leaf, type: http, server: 127.0.0.1, port: 8080}]";
        let provider = imported.join("providers/fixture.yaml");
        fs::write(&provider, payload).unwrap();
        let requested = Path::new("./providers/fixture.yaml");
        let initial = snapshot(&imported, "synthetic-source-a", src, requested).unwrap();
        assert_eq!(initial.relative, Path::new("providers/fixture.yaml"));
        assert_eq!(initial.payload_sha, hash(payload));
        assert_ne!(
            initial,
            snapshot(&imported, "synthetic-source-b", src, requested).unwrap()
        );
        assert_ne!(
            initial,
            snapshot(&imported, "synthetic-source-a", b"changed", requested).unwrap()
        );
        assert!(snapshot(
            &imported,
            "synthetic-source-a",
            src,
            Path::new("../fixture.yaml")
        )
        .is_none());
        assert!(snapshot(&runtime, "synthetic-source-a", src, requested).is_none());
        assert_eq!(
            checked_runtime(src).err(),
            Some(ImportError::ProviderOptions)
        );
        assert_eq!(fs::read(&primary).unwrap(), src);
        assert_eq!(fs::read(&provider).unwrap(), payload);
        assert_eq!(fs::read_dir(&runtime).unwrap().count(), 0);
        // A separately simulated refresh retires the old payload identity.
        fs::write(&provider, b"proxies: []").unwrap();
        assert_ne!(
            initial,
            snapshot(&imported, "synthetic-source-a", src, requested).unwrap()
        );
    }

    #[cfg(unix)]
    #[test]
    fn future_fixture_rejects_relative_escape_absolute_and_symlink_aliases() {
        use std::os::unix::fs::symlink;
        let sandbox = Sandbox::new();
        let imported = sandbox.0.join("imported");
        fs::create_dir_all(imported.join("providers")).unwrap();
        let outside = sandbox.0.join("outside.yaml");
        fs::write(&outside, b"payload: [example.invalid]").unwrap();
        symlink(&outside, imported.join("providers/link.yaml")).unwrap();
        symlink(&sandbox.0, imported.join("providers/escape")).unwrap();
        for path in [
            outside,
            PathBuf::from("providers/../../outside.yaml"),
            PathBuf::from("providers/link.yaml"),
            PathBuf::from("providers/escape/outside.yaml"),
        ] {
            assert!(snapshot(&imported, "synthetic-source-a", STATIC.as_bytes(), &path).is_none());
        }
    }
}
