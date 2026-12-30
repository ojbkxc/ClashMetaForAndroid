//! One-call optional worker. No user arguments/environment or external
//! endpoints. Sandbox before first input byte; no in-app fallback.
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn main() {
    use lxseek_rust_plugin_contract::{negotiate, EntryPoint, HostOffer, PluginCapability};
    use lxseek_rust_plugin_execution::{
        linux_worker, read_request, write_error, write_success, WorkerCode, WorkerReceipt,
        WORKER_READY,
    };
    use lxseek_rust_plugin_runtime::{evaluate_rank_hint, RuntimeError};
    use std::collections::BTreeSet;
    use std::io::Write;

    // Refuse direct arguments or inherited environment. Host launches only
    // reviewed worker bytes under a trusted platform policy.
    if std::env::args_os().count() != 1
        || std::env::vars_os().next().is_some()
        || linux_worker::isolate().is_err()
    {
        std::process::exit(77)
    }
    let mut out = std::io::stdout().lock();
    if out
        .write_all(WORKER_READY)
        .and_then(|_| out.flush())
        .is_err()
    {
        std::process::exit(1)
    }
    let req = match read_request(std::io::stdin().lock()) {
        Ok(v) => v,
        Err(_) => {
            let _ = write_error(&mut out, WorkerCode::InvalidFrame);
            return;
        }
    };
    let caps = BTreeSet::from([PluginCapability::RankHint]);
    let host = HostOffer {
        major: 1,
        minor: 0,
        entrypoints: BTreeSet::from([EntryPoint::RankHint]),
        capabilities: caps.clone(),
        ceilings: req.ceilings,
    };
    // This is NOT user approval. The parent independently checked installed
    // pack/trust/current consent/lease before delivering frame; worker
    // reconstructs only its local supported pure transformation ceiling.
    let offer = match negotiate(&req.manifest, &host, &caps) {
        Ok(v) => v,
        Err(_) => {
            let _ = write_error(&mut out, WorkerCode::Unauthorized);
            return;
        }
    };
    match evaluate_rank_hint(&req.manifest, &offer, &req.payload, &req.input) {
        Ok(r) => {
            let receipt = WorkerReceipt {
                output: r.output,
                fuel_used: r.fuel_used,
                elapsed_ms: r.elapsed_ms,
            };
            if write_success(&mut out, &receipt, offer.ceilings()).is_err() {
                std::process::exit(1)
            }
        }
        Err(e) => {
            let code = match e {
                RuntimeError::Unauthorized => WorkerCode::Unauthorized,
                RuntimeError::InvalidModule => WorkerCode::InvalidModule,
                RuntimeError::DigestMismatch => WorkerCode::DigestMismatch,
                RuntimeError::ForbiddenImport => WorkerCode::ForbiddenImport,
                RuntimeError::InvalidExports => WorkerCode::InvalidExports,
                RuntimeError::Limit => WorkerCode::Limit,
                RuntimeError::MemoryLimit => WorkerCode::MemoryLimit,
                RuntimeError::FuelExhausted => WorkerCode::FuelExhausted,
                RuntimeError::GuestTrap => WorkerCode::GuestTrap,
                RuntimeError::InvalidOutput => WorkerCode::InvalidOutput,
                RuntimeError::Deadline => WorkerCode::Deadline,
            };
            if write_error(&mut out, code).is_err() {
                std::process::exit(1)
            }
        }
    }
}

#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
fn main() {
    std::process::exit(77)
}
