//! Optional native owner consent issuer. No automatic downloads or persistent approvals.
use super::coordinator::{ConsentScope, NativeAuthority, TransferError, TransferSession};
use lxseek_rust_plugin_manager::native_input::{ordinary_uid, read_local, trust_snapshot};
use lxseek_rust_plugin_package::*;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const REVIEW_TIMEOUT: Duration = Duration::from_secs(30);
const LEASE_TIMEOUT: Duration = Duration::from_secs(300);
fn denied<T>() -> Result<T, TransferError> {
    Err(TransferError::Consent)
}
fn wall_now() -> Result<u64, TransferError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| TransferError::Consent)
}
fn foreground(fd: i32) -> bool {
    // SAFETY: tty and process-group queries have no writable pointers.
    unsafe { libc::isatty(fd) == 1 && libc::tcgetpgrp(fd) == libc::getpgrp() }
}
fn terminal_line(tty: &mut fs::File, deadline: Instant) -> Result<Vec<u8>, TransferError> {
    let fd = tty.as_raw_fd();
    let mut line = Vec::with_capacity(96);
    while line.len() < 96 {
        if !foreground(fd) {
            return denied();
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(TransferError::Consent)?;
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one initialized pollfd.
        let n = unsafe { libc::poll(&mut pfd, 1, remaining.as_millis().clamp(1, 30_000) as i32) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if n <= 0 || pfd.revents & libc::POLLIN == 0 {
            return denied();
        }
        let mut byte = [0; 1];
        match tty.read(&mut byte) {
            Ok(1) => {
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    if Instant::now() >= deadline || !foreground(fd) {
                        return denied();
                    }
                    return Ok(line);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock
                ) =>
            {
                continue
            }
            _ => return denied(),
        }
    }
    denied()
}
fn exact_confirmation(line: &[u8], nonce: &str) -> bool {
    line == format!("approve {nonce}\n").as_bytes()
}
fn terminal_challenge(description: &str) -> Result<(), TransferError> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open("/dev/tty")
        .map_err(|_| TransferError::Consent)?;
    let fd = tty.as_raw_fd();
    if !foreground(fd) {
        return denied();
    }
    let mut random = [0; 32];
    getrandom::getrandom(&mut random).map_err(|_| TransferError::Consent)?;
    let nonce = Digest::of(&random).hex();
    // SAFETY: verified foreground controlling terminal.
    if unsafe { libc::tcflush(fd, libc::TCIFLUSH) } != 0 {
        return denied();
    }
    writeln!(
        tty,
        "{description}\nType approve {nonce} and Enter (30 seconds):"
    )
    .map_err(|_| TransferError::Consent)?;
    tty.flush().map_err(|_| TransferError::Consent)?;
    if !exact_confirmation(
        &terminal_line(&mut tty, Instant::now() + REVIEW_TIMEOUT)?,
        &nonce,
    ) {
        return denied();
    }
    Ok(())
}
/// Paths and expected digests are chosen by the native owner, never a guest.
pub(super) struct NativeInputs {
    pub market_file: PathBuf,
    pub market_digest: Digest,
    pub package_file: PathBuf,
    pub package_digest: Digest,
}
impl NativeInputs {
    fn current(&self) -> Result<(MarketTrust, TrustStore), TransferError> {
        let uid = ordinary_uid().map_err(|_| TransferError::Consent)?;
        let bytes =
            read_local(&self.market_file, 1024, uid, true).map_err(|_| TransferError::Consent)?;
        if Digest::of(&bytes) != self.market_digest {
            return denied();
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| TransferError::Consent)?;
        let mut f = text.split_ascii_whitespace();
        let source = SourceId::new(f.next().ok_or(TransferError::Consent)?)
            .map_err(|_| TransferError::Consent)?;
        let release = f.next().ok_or(TransferError::Consent)?;
        let key = Digest::parse(f.next().ok_or(TransferError::Consent)?)
            .ok_or(TransferError::Consent)?
            .bytes();
        if f.next().is_some() {
            return denied();
        }
        let market = MarketTrust::new(source, release, key)?;
        let packages = trust_snapshot(&self.package_file, self.package_digest, uid)
            .map_err(|_| TransferError::Consent)?;
        Ok((market, packages))
    }
}
struct Lease {
    expires: Instant,
    revoked: bool,
    last_wall: u64,
}
pub(super) struct NativeTransferAuthority {
    inputs: NativeInputs,
    checkpoints: MarketCheckpointStore,
    scope: ConsentScope,
    offer: ReviewedMarketOffer,
    root: PathBuf,
    lease: Mutex<Lease>,
}
impl NativeTransferAuthority {
    pub(super) fn issue(
        inputs: NativeInputs,
        checkpoint_root: &Path,
        job_root: &Path,
        index_path: &Path,
        signature_path: &Path,
        id: &str,
        target: MarketTarget,
    ) -> Result<Self, TransferError> {
        let uid = ordinary_uid().map_err(|_| TransferError::Consent)?;
        if !job_root.is_absolute()
            || job_root
                .canonicalize()
                .map_err(|_| TransferError::Consent)?
                != job_root
            || checkpoint_root.starts_with(job_root)
            || job_root.starts_with(checkpoint_root)
            || [
                index_path,
                signature_path,
                inputs.market_file.as_path(),
                inputs.package_file.as_path(),
            ]
            .iter()
            .any(|p| p.starts_with(job_root))
        {
            return denied();
        }
        let job = fs::symlink_metadata(job_root).map_err(|_| TransferError::Consent)?;
        if !job.is_dir() || job.uid() != uid || job.mode() & 0o7777 != 0o700 {
            return denied();
        }
        let checkpoints = MarketCheckpointStore::open(checkpoint_root)?;
        let (market, packages) = inputs.current()?;
        let now = wall_now()?;
        let current = checkpoints.checkpoint(&market)?;
        let raw = read_local(index_path, MAX_MARKET_INDEX, uid, true)
            .map_err(|_| TransferError::Consent)?;
        let sig = read_local(signature_path, 64, uid, true).map_err(|_| TransferError::Consent)?;
        if sig.len() != 64 {
            return denied();
        }
        let index = verify_market_index(&market, &raw, &sig, Some(now), Some(current))?;
        if index.checkpoint() != current {
            return denied();
        }
        let offer = index.review_offer(&market, Some(now), Some(current), id, target)?;
        offer.check_package_trust(&packages)?;
        let m = offer.metadata();
        terminal_challenge(&format!("Download one exact signed plugin only (no install or execution)\nSource: {}\nRelease: {}\nPlugin: {} {}\nAsset: {}\nTarget: {:?}\nBytes: {}\nPackage SHA256: {}\nManifest SHA256: {}\nSigner SHA256: {}\nCatalogue revision: {}\nCatalogue SHA256: {}\nPrivate job: {:?}",offer.source().as_str(),offer.release(),m.id,m.version,offer.asset(),target,offer.size(),m.pack_sha256,m.manifest_sha256,m.signer_key_sha256,current.revision,current.index_digest.hex(),job_root))?;
        let (market, packages) = inputs.current()?;
        let confirmed = wall_now()?;
        if confirmed < now {
            return denied();
        }
        offer.revalidate(
            &market,
            Some(confirmed),
            Some(checkpoints.checkpoint(&market)?),
        )?;
        offer.check_package_trust(&packages)?;
        Ok(Self {
            scope: ConsentScope::new(job_root, &offer),
            inputs,
            checkpoints,
            offer,
            root: job_root.to_owned(),
            lease: Mutex::new(Lease {
                expires: Instant::now() + LEASE_TIMEOUT,
                revoked: false,
                last_wall: confirmed,
            }),
        })
    }
    pub(super) fn scope(&self) -> ConsentScope {
        self.scope.clone()
    }
    pub(super) fn offer(&self) -> &ReviewedMarketOffer {
        &self.offer
    }
    pub(super) fn revoke(&self) -> Result<(), TransferError> {
        self.lease
            .lock()
            .map_err(|_| TransferError::Consent)?
            .revoked = true;
        Ok(())
    }
}
impl NativeAuthority for NativeTransferAuthority {
    fn authorized<T>(
        &self,
        scope: &ConsentScope,
        op: impl FnOnce(
            &MarketTrust,
            &TrustStore,
            u64,
            &MarketCheckpointStore,
        ) -> Result<T, TransferError>,
    ) -> Result<T, TransferError> {
        let mut lease = self.lease.lock().map_err(|_| TransferError::Consent)?;
        if scope != &self.scope || lease.revoked || Instant::now() >= lease.expires {
            return denied();
        }
        let now = wall_now()?;
        if now < lease.last_wall {
            lease.revoked = true;
            return denied();
        }
        let pair = self.inputs.current().and_then(|(market, packages)| {
            let c = self.checkpoints.checkpoint(&market)?;
            self.offer.revalidate(&market, Some(now), Some(c))?;
            self.offer.check_package_trust(&packages)?;
            Ok((market, packages))
        });
        let (market, packages) = match pair {
            Ok(pair) => pair,
            Err(e) => {
                lease.revoked = true;
                return Err(e);
            }
        };
        lease.last_wall = now;
        if Instant::now() >= lease.expires {
            lease.revoked = true;
            return denied();
        }
        op(&market, &packages, now, &self.checkpoints)
    }
    fn authorized_cancel<T>(
        &self,
        scope: &ConsentScope,
        op: impl FnOnce() -> Result<T, TransferError>,
    ) -> Result<T, TransferError> {
        let mut lease = self.lease.lock().map_err(|_| TransferError::Consent)?;
        if scope != &self.scope {
            return denied();
        }
        terminal_challenge(&format!("Cancel one private plugin download\nRelease: {}\nAsset: {}\nPackage SHA256: {}\nJob: {:?}",self.offer.release(),self.offer.asset(),self.offer.metadata().pack_sha256,self.root))?;
        lease.revoked = true;
        op()
    }
}

/// Explicit foreground native invocation. Only fixed official HTTPS asset
/// requests are possible. Review-only never starts the network; download or
/// resume stage exact signed bytes but never install or execute the package.
pub fn run_native_cli(args: &[String]) -> Result<String, &'static str> {
    let run = || -> Result<String, TransferError> {
        if args.len() != 19
            || args[1] != "--market-trust"
            || args[3] != "--market-sha256"
            || args[5] != "--package-trust"
            || args[7] != "--package-sha256"
            || args[9] != "--checkpoint-root"
            || args[11] != "--job-root"
            || args[13] != "--index"
            || args[15] != "--index-sig"
            || args[17] != "--plugin"
        {
            return denied();
        }
        let mode = args[0].as_str();
        let (resume, review_only, max_chunks) = if mode == "review" {
            (false, true, 0)
        } else if mode == "download" {
            (false, false, 0)
        } else if mode == "resume" {
            (true, false, 0)
        } else if let Some(v) = mode.strip_prefix("download-pause-after=") {
            let n = v.parse::<u32>().map_err(|_| TransferError::Consent)?;
            if n == 0 || n > 4096 || n.to_string() != v {
                return denied();
            }
            (false, false, n)
        } else if let Some(v) = mode.strip_prefix("resume-pause-after=") {
            let n = v.parse::<u32>().map_err(|_| TransferError::Consent)?;
            if n == 0 || n > 4096 || n.to_string() != v {
                return denied();
            }
            (true, false, n)
        } else {
            return denied();
        };
        let target = match std::env::consts::ARCH {
            "x86_64" => MarketTarget::LinuxAmd64,
            "aarch64" => MarketTarget::LinuxArm64,
            _ => return denied(),
        };
        let inputs = NativeInputs {
            market_file: PathBuf::from(&args[2]),
            market_digest: Digest::parse(&args[4]).ok_or(TransferError::Consent)?,
            package_file: PathBuf::from(&args[6]),
            package_digest: Digest::parse(&args[8]).ok_or(TransferError::Consent)?,
        };
        let authority = NativeTransferAuthority::issue(
            inputs,
            Path::new(&args[10]),
            Path::new(&args[12]),
            Path::new(&args[14]),
            Path::new(&args[16]),
            &args[18],
            target,
        )?;
        if review_only {
            authority.revoke()?;
            return Ok("reviewed; no network, stage or retained consent".into());
        }
        let mut session = TransferSession::start_official(
            authority.scope(),
            authority.offer(),
            resume,
            &authority,
        )?;
        let mut chunk = [0u8; MAX_DOWNLOAD_CHUNK];
        let mut count = 0;
        loop {
            let n = session.step(&mut chunk, &authority)?;
            if n == 0 {
                let bytes = session.progress().committed;
                session.finish(&authority)?;
                authority.revoke()?;
                return Ok(format!("verified download: {bytes} bytes; not installed"));
            }
            count += 1;
            if max_chunks != 0
                && count == max_chunks
                && session.progress().received < session.progress().total
            {
                let progress = session.pause(&authority)?;
                authority.revoke()?;
                return Ok(format!(
                    "paused: {}/{} bytes committed",
                    progress.committed, progress.total
                ));
            }
        }
    };
    run().map_err(|_| "plugin_transfer_unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_challenge_never_accepts_piped_alias_or_stale() {
        let n = "0123456789abcdef".repeat(4);
        assert!(exact_confirmation(format!("approve {n}\n").as_bytes(), &n));
        for wrong in [
            format!("{n}\n"),
            format!("approve {n}\n\n"),
            format!("approve {n}"),
            format!("cancel {n}\n"),
            "approve 000\n".into(),
        ] {
            assert!(!exact_confirmation(wrong.as_bytes(), &n));
        }
        let mut ordinary = fs::File::open("/dev/null").unwrap();
        assert!(terminal_line(&mut ordinary, Instant::now() + Duration::from_secs(1)).is_err());
    }
}
