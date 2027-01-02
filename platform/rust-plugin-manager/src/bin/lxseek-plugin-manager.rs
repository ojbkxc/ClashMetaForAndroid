//! Foreground local CLI: management by default; separate rank-cli feature for\n//! explicitly approved one-shot offline ranking. No downloads or background service.
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("unsupported_platform");
    std::process::exit(4);
}
#[cfg(target_os = "linux")]
mod linux {
    use lxseek_rust_plugin_manager::*;
    use lxseek_rust_plugin_package::*;
    use serde::{Deserialize, Deserializer, Serialize};
    use std::{
        fmt,
        fs::{self, OpenOptions},
        io::{Read, Write},
        os::unix::fs::{MetadataExt, OpenOptionsExt},
        path::{Path, PathBuf},
    };

    const MAX_TRUST: usize = 64 * 1024;
    const HELP: &str = "lxseek-plugin-manager --store ABS_DIR --trust ABS_JSON --trust-sha256 HEX64 COMMAND\n\
        Commands:\n  list [SOURCE ABS_LXWP]\n  install ID SOURCE ABS_LXWP\n  update ID SOURCE ABS_LXWP\n  disable ID\n  reopen ID\n  rollback ID TARGET_PACK_SHA256\n  remove ID\n\
        Metadata only; no plugin execution. Mutations require an interactive terminal.\n\
        Exit codes: 0 verified result, 2 invalid input, 3 denied/expired, 4 unavailable/unverified, 5 conflict/busy, 6 recovery required or result unknown.\n";
    fn set_once<T, E: serde::de::Error>(slot: &mut Option<T>, value: T) -> Result<(), E> {
        if slot.is_some() {
            return Err(E::custom("duplicate field"));
        }
        *slot = Some(value);
        Ok(())
    }
    struct TrustFile {
        schema_version: u32,
        sources: Vec<Source>,
    }
    impl<'de> Deserialize<'de> for TrustFile {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            use serde::de::{Error, MapAccess, Visitor};
            struct TrustVisitor;
            impl<'de> Visitor<'de> for TrustVisitor {
                type Value = TrustFile;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("trust file object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<TrustFile, A::Error> {
                    let mut schema_version = None;
                    let mut sources = None;
                    while let Some(key) = map.next_key::<String>()? {
                        match key.as_str() {
                            "schema_version" => set_once(&mut schema_version, map.next_value()?)?,
                            "sources" => set_once(&mut sources, map.next_value()?)?,
                            _ => return Err(A::Error::custom("unknown field")),
                        }
                    }
                    Ok(TrustFile {
                        schema_version: schema_version
                            .ok_or_else(|| A::Error::custom("missing field"))?,
                        sources: sources.ok_or_else(|| A::Error::custom("missing field"))?,
                    })
                }
            }
            deserializer.deserialize_map(TrustVisitor)
        }
    }
    struct Source {
        source_id: String,
        signer_id: String,
        public_key_hex: String,
        allowed_ids: Vec<String>,
        revoked: bool,
    }
    impl<'de> Deserialize<'de> for Source {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            use serde::de::{Error, MapAccess, Visitor};
            struct SourceVisitor;
            impl<'de> Visitor<'de> for SourceVisitor {
                type Value = Source;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("trust source object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Source, A::Error> {
                    let mut source_id = None;
                    let mut signer_id = None;
                    let mut public_key_hex = None;
                    let mut allowed_ids = None;
                    let mut revoked = None;
                    while let Some(key) = map.next_key::<String>()? {
                        match key.as_str() {
                            "source_id" => set_once(&mut source_id, map.next_value()?)?,
                            "signer_id" => set_once(&mut signer_id, map.next_value()?)?,
                            "public_key_hex" => set_once(&mut public_key_hex, map.next_value()?)?,
                            "allowed_ids" => set_once(&mut allowed_ids, map.next_value()?)?,
                            "revoked" => set_once(&mut revoked, map.next_value()?)?,
                            _ => return Err(A::Error::custom("unknown field")),
                        }
                    }
                    Ok(Source {
                        source_id: source_id.ok_or_else(|| A::Error::custom("missing field"))?,
                        signer_id: signer_id.ok_or_else(|| A::Error::custom("missing field"))?,
                        public_key_hex: public_key_hex
                            .ok_or_else(|| A::Error::custom("missing field"))?,
                        allowed_ids: allowed_ids
                            .ok_or_else(|| A::Error::custom("missing field"))?,
                        revoked: revoked.ok_or_else(|| A::Error::custom("missing field"))?,
                    })
                }
            }
            deserializer.deserialize_map(SourceVisitor)
        }
    }
    struct Args {
        root: PathBuf,
        trust: PathBuf,
        digest: Digest,
        action: Option<Action>,
        id: Option<String>,
        offer: Option<(SourceId, PathBuf)>,
        rollback: Option<Digest>,
    }
    fn parse_base(args: &[String]) -> Result<Args, Failure> {
        if args.len() < 6
            || args[0] != "--store"
            || args[2] != "--trust"
            || args[4] != "--trust-sha256"
        {
            return Err(Failure::Invalid);
        }
        let parsed = Args {
            root: args[1].clone().into(),
            trust: args[3].clone().into(),
            digest: Digest::parse(&args[5]).ok_or(Failure::Invalid)?,
            action: None,
            id: None,
            offer: None,
            rollback: None,
        };
        // Store and trust are separate explicitly chosen locations. No automatic
        // discovery, environment-controlled default or URL resolution.
        if !parsed.root.is_absolute()
            || !parsed.trust.is_absolute()
            || parsed.trust.starts_with(&parsed.root)
        {
            return Err(Failure::Invalid);
        }
        Ok(parsed)
    }
    fn parse(args: &[String]) -> Result<Args, Failure> {
        if !(7..=10).contains(&args.len()) {
            return Err(Failure::Invalid);
        }
        let mut parsed = parse_base(args)?;
        let make_offer = |s: &str, p: &str| {
            let path = PathBuf::from(p);
            if !path.is_absolute() || path.starts_with(&parsed.root) || path == parsed.trust {
                return Err(Failure::Invalid);
            }
            Ok((SourceId::new(s).map_err(|_| Failure::Invalid)?, path))
        };
        let rest = &args[7..];
        match (args[6].as_str(), rest.len()) {
            ("list", 0) => {}
            ("list", 2) => parsed.offer = Some(make_offer(&rest[0], &rest[1])?),
            ("install", 3) | ("update", 3) => {
                parsed.action = Some(if args[6] == "install" {
                    Action::Install
                } else {
                    Action::Update
                });
                parsed.id = Some(rest[0].clone());
                parsed.offer = Some(make_offer(&rest[1], &rest[2])?);
            }
            ("disable", 1) | ("reopen", 1) | ("remove", 1) | ("rollback", 2) => {
                parsed.action = Some(match args[6].as_str() {
                    "disable" => Action::Disable,
                    "reopen" => Action::ReopenInactive,
                    "rollback" => Action::Rollback,
                    _ => Action::Remove,
                });
                parsed.id = Some(rest[0].clone());
                if parsed.action == Some(Action::Rollback) {
                    parsed.rollback = Some(Digest::parse(&rest[1]).ok_or(Failure::Invalid)?);
                }
            }
            _ => return Err(Failure::Invalid),
        }
        if parsed
            .id
            .as_ref()
            .is_some_and(|id| lxseek_rust_plugin_contract::PluginId::parse(id).is_err())
        {
            return Err(Failure::Invalid);
        }
        Ok(parsed)
    }
    fn ordinary_uid() -> Result<u32, Failure> {
        // SAFETY: libc UID getters have no inputs/pointers.
        let (uid, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
        if uid == 0 || uid != effective {
            Err(Failure::Unauthorized)
        } else {
            Ok(uid)
        }
    }
    fn read_local(path: &Path, limit: usize, uid: u32, private: bool) -> Result<Vec<u8>, Failure> {
        // Refuse symlinks (including ancestors), devices, FIFOs and alias names.
        // Trust must be 0600; a public package may be readable by others but
        // neither input may be writable by anyone else. Same UID is the limit
        // of this local trust model. Never walk or search an input directory.
        if !path.is_absolute() || path.canonicalize().map_err(|_| Failure::Invalid)? != path {
            return Err(Failure::Invalid);
        }
        for ancestor in path.ancestors().skip(1) {
            let m = fs::symlink_metadata(ancestor).map_err(|_| Failure::Invalid)?;
            if !m.is_dir()
                || (m.uid() != uid && m.uid() != 0)
                || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
            {
                return Err(Failure::Invalid);
            }
        }
        let selected = fs::symlink_metadata(path).map_err(|_| Failure::Invalid)?;
        // Do not open a pre-existing device/pseudo-file even with NONBLOCK.
        if !selected.is_file() {
            return Err(Failure::Invalid);
        }
        let mut f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| Failure::Unavailable)?;
        let before = f.metadata().map_err(|_| Failure::Unavailable)?;
        let mode = before.mode() & 0o7777;
        if before.dev() != selected.dev()
            || before.ino() != selected.ino()
            || !before.is_file()
            || before.uid() != uid
            || before.nlink() != 1
            || mode & 0o7022 != 0
            || (private && mode != 0o600)
            || before.len() == 0
            || before.len() > limit as u64
        {
            return Err(Failure::Invalid);
        }
        let mut bytes = Vec::with_capacity(before.len() as usize);
        (&mut f)
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Failure::Unavailable)?;
        let after = f.metadata().map_err(|_| Failure::Unavailable)?;
        let same = |a: &fs::Metadata, b: &fs::Metadata| {
            a.dev() == b.dev()
                && a.ino() == b.ino()
                && a.len() == b.len()
                && a.mode() == b.mode()
                && a.uid() == b.uid()
                && a.nlink() == b.nlink()
                && a.mtime() == b.mtime()
                && a.mtime_nsec() == b.mtime_nsec()
                && a.ctime() == b.ctime()
                && a.ctime_nsec() == b.ctime_nsec()
        };
        if bytes.len() as u64 != before.len()
            || !same(&before, &after)
            || !same(
                &before,
                &fs::symlink_metadata(path).map_err(|_| Failure::Conflict)?,
            )
        {
            return Err(Failure::Conflict);
        }
        Ok(bytes)
    }
    fn trust_snapshot(args: &Args, uid: u32) -> Result<TrustStore, Failure> {
        let bytes = read_local(&args.trust, MAX_TRUST, uid, true)?;
        if Digest::of(&bytes) != args.digest {
            return Err(Failure::Unverified);
        }
        let doc: TrustFile = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
        if doc.schema_version != 1 || doc.sources.len() > 64 {
            return Err(Failure::Invalid);
        }
        let sources = doc
            .sources
            .into_iter()
            .map(|source| {
                let id = SourceId::new(&source.source_id).map_err(|_| Failure::Invalid)?;
                // Digest parser only performs exact lowercase 64-digit hex decoding.
                // This field is a raw Ed25519 PUBLIC key, never private material.
                let key = Digest::parse(&source.public_key_hex)
                    .ok_or(Failure::Invalid)?
                    .bytes();
                let trusted = TrustedSource::new(&source.signer_id, key, source.allowed_ids)
                    .map_err(|_| Failure::Unverified)?;
                Ok((
                    id,
                    if source.revoked {
                        trusted.revoked()
                    } else {
                        trusted
                    },
                ))
            })
            .collect::<Result<Vec<_>, Failure>>()?;
        TrustStore::new(sources).map_err(|_| Failure::Unverified)
    }
    fn stamp(view: &StampView) -> Result<CatalogStamp, Failure> {
        Ok(CatalogStamp {
            revision: view
                .revision
                .parse()
                .map_err(|_| Failure::RecoveryRequired)?,
            digest: Digest::parse(&view.digest).ok_or(Failure::RecoveryRequired)?,
        })
    }
    #[path = "../../../../rust-shared/hex_util.rs"]
    mod hex_util;

    fn request_id() -> Result<String, Failure> {
        hex_util::random_nonzero_hex::<16>(|bytes| getrandom::getrandom(bytes).is_ok())
            .ok_or(Failure::Unavailable)
    }
    #[inline(never)]
    fn write_stdout_line(bytes: &[u8]) -> Result<(), Failure> {
        let mut out = std::io::stdout().lock();
        out.write_all(bytes).map_err(|_| Failure::Unavailable)?;
        out.write_all(b"\n").map_err(|_| Failure::Unavailable)?;
        out.flush().map_err(|_| Failure::Unavailable)
    }
    fn emit(v: &impl Serialize) -> Result<(), Failure> {
        let bytes = serde_json::to_vec(v).map_err(|_| Failure::Unavailable)?;
        write_stdout_line(&bytes)
    }
    #[inline(never)]
    fn run(args: Args) -> Result<u8, Failure> {
        let uid = ordinary_uid()?;
        // The CLI uses the actual store API and never touches catalogue state
        // itself. The user has to explicitly provision an empty private root.
        let trust = trust_snapshot(&args, uid)?;
        let offers = args
            .offer
            .as_ref()
            .map(|(source, path)| {
                Ok(OfferInput {
                    source: source.clone(),
                    bytes: read_local(path, MAX_PACK, uid, false)?,
                })
            })
            .transpose()?;
        let (mut m, owner) = LocalManager::open(&args.root, trust, offers)?;
        let view = m.inventory(&owner)?;
        let Some(action) = args.action else {
            let recovery = view.rows.iter().any(|r| {
                r.installed
                    .as_ref()
                    .is_some_and(|v| v.state == InstalledState::NeedsRecovery)
            });
            emit(&view)?;
            return Ok(if recovery { 6 } else { 0 });
        };
        let id = args.id.clone().ok_or(Failure::Invalid)?;
        let row = view
            .rows
            .iter()
            .find(|r| r.id == id)
            .ok_or(Failure::Unavailable)?;
        if row
            .installed
            .as_ref()
            .is_some_and(|v| v.state == InstalledState::NeedsRecovery)
        {
            return Err(Failure::RecoveryRequired);
        }
        if !row.actions.contains(&action) {
            return Err(Failure::Conflict);
        }
        let previous = row
            .installed
            .as_ref()
            .and_then(|v| v.package.as_ref())
            .map(|p| Digest::parse(p.pack_sha()).ok_or(Failure::RecoveryRequired))
            .transpose()?;
        let next = match action {
            Action::Install | Action::Update => Some(
                Digest::parse(
                    row.catalog
                        .as_ref()
                        .ok_or(Failure::Unverified)?
                        .package
                        .pack_sha(),
                )
                .ok_or(Failure::Unverified)?,
            ),
            Action::ReopenInactive => previous,
            Action::Rollback => args.rollback,
            _ => None,
        };
        let review = m.plan(
            &owner,
            Request {
                scope: owner.scope().clone(),
                request_id: request_id()?,
                expected: stamp(&view.inventory)?,
                id,
                action,
                previous,
                next,
            },
        )?;
        let confirmation = owner.confirm_on_terminal(&review)?;
        // A changed/revoked trust file while the user was reviewing invalidates
        // this invocation. Do not silently re-read approval against a new trust
        // root. The in-memory checked artifact remains the exact reviewed bytes.
        trust_snapshot(&args, uid)?;
        let receipt = m.apply(&owner, confirmation)?;
        let code = match receipt.outcome {
            Outcome::Applied => 0,
            Outcome::Unknown => 6,
            Outcome::Failed => failure_code(receipt.failure.unwrap_or(Failure::Unavailable)),
        };
        // The durable operation may already have happened if stdout failed.
        // Never label a lost receipt as an ordinary retryable failure.
        if emit(&receipt).is_err() {
            return Err(Failure::RecoveryRequired);
        }
        Ok(code)
    }
    fn failure_code(f: Failure) -> u8 {
        match f {
            Failure::Invalid | Failure::Capacity => 2,
            Failure::Unauthorized | Failure::Denied | Failure::Expired => 3,
            Failure::Unavailable | Failure::Unverified => 4,
            Failure::Conflict | Failure::Busy => 5,
            Failure::RecoveryRequired => 6,
        }
    }
    #[cfg(all(
        feature = "rank-cli",
        target_pointer_width = "64",
        target_endian = "little",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    mod rank_once;

    fn dispatch(args: &[String]) -> Result<u8, Failure> {
        #[cfg(all(
            feature = "rank-cli",
            target_pointer_width = "64",
            target_endian = "little",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))]
        if args.get(6).is_some_and(|command| command == "rank-once") {
            return rank_once::run(args);
        }
        parse(args).and_then(run)
    }

    pub fn main() -> u8 {
        let args = std::env::args_os()
            .skip(1)
            .map(|s| s.into_string().map_err(|_| Failure::Invalid))
            .collect::<Result<Vec<_>, _>>();
        if args.as_ref().is_ok_and(|a| a.as_slice() == ["--help"]) {
            #[cfg(not(all(
                feature = "rank-cli",
                target_pointer_width = "64",
                target_endian = "little",
                any(target_arch = "x86_64", target_arch = "aarch64")
            )))]
            print!("{HELP}");
            #[cfg(all(
                feature = "rank-cli",
                target_pointer_width = "64",
                target_endian = "little",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ))]
            {
                print!(
                    "{}",
                    HELP.replace(
                        "Metadata only; no plugin execution.",
                        "Metadata commands do not execute plugins."
                    )
                );
                print!("{}", rank_once::HELP);
            }
            return 0;
        }
        match args.and_then(|a| dispatch(&a)) {
            Ok(code) => code,
            Err(failure) => {
                // Stable redacted code only. No raw paths, file contents or
                // trust material on an error surface.
                let _ = writeln!(
                    std::io::stderr(),
                    "plugin_manager: \"{}\"",
                    failure.as_str()
                );
                failure_code(failure)
            }
        }
    }
}
#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(i32::from(linux::main()));
}
