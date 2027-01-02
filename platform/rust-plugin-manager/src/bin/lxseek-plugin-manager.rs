//! Foreground local CLI: management by default; separate rank-cli feature for\n//! explicitly approved one-shot offline ranking. No downloads or background service.
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("unsupported_platform");
    std::process::exit(4);
}
#[cfg(target_os = "linux")]
mod linux {
    #[cfg(all(
        feature = "rank-cli",
        target_pointer_width = "64",
        target_endian = "little",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    use lxseek_rust_plugin_manager::native_input::MAX_TRUST;
    use lxseek_rust_plugin_manager::native_input::{ordinary_uid, read_local};
    use lxseek_rust_plugin_manager::*;
    use lxseek_rust_plugin_package::*;
    use serde::Serialize;
    #[cfg(all(
        feature = "rank-cli",
        target_pointer_width = "64",
        target_endian = "little",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    use std::{fs, os::unix::fs::MetadataExt, path::Path};
    use std::{io::Write, path::PathBuf};
    const HELP: &str = "lxseek-plugin-manager --store ABS_DIR --trust ABS_JSON --trust-sha256 HEX64 COMMAND\n\
        Commands:\n  list [SOURCE ABS_LXWP]\n  install ID SOURCE ABS_LXWP\n  update ID SOURCE ABS_LXWP\n  disable ID\n  reopen ID\n  rollback ID TARGET_PACK_SHA256\n  remove ID\n\
        Metadata only; no plugin execution. Mutations require an interactive terminal.\n\
        Exit codes: 0 verified result, 2 invalid input, 3 denied/expired, 4 unavailable/unverified, 5 conflict/busy, 6 recovery required or result unknown.\n";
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
    fn trust_snapshot(args: &Args, uid: u32) -> Result<TrustStore, Failure> {
        lxseek_rust_plugin_manager::native_input::trust_snapshot(&args.trust, args.digest, uid)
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
