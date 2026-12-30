# Private optional Linux worker/supervisor candidate

This is a second independent execution increment. Not linked into Android,
Meow, Mihomo, default host, core control service or any data plane. No product,
installer, endpoint, APK, default background process, or automatic plugin
activation. Default Cargo features are empty (pure bounded wire contract).
The `worker` feature builds `lxseek-plugin-worker` and links the separate
Wasmi interpreter. The `supervisor` feature uses the package/store + typed
contract but MUST have no Wasmi dependency in the actual normal feature graph.
A combined feature test is synthetic host-side testing only, not a product
build. Keep signed artifact distribution and grants separate.

## Current supported candidate boundary

Linux 64-bit little-endian x86_64/aarch64 code only. Verify each native host
architecture separately; cross-build does not prove runtime/kernel support.
Other OS targets may compile wire types but have no execution adapter;
never silently use an in-process fallback. Linux candidate must pass actual
kernel sandbox and signed installed worker integration tests on an unprivileged
host. **Default product enablement remains false** until the optional platform
owner and user approval/revocation integration is separately verified.

1. Trusted host provisions an independently verified optional worker binary
   digest in a canonical uid-owned 0700 directory, fixed filename only.
   Supervisor accepts no guest/plugin-supplied paths, args, environment or
   arbitrary command. Copy a single nofollow regular-file handle (bounded
   size, ELF64 native machine, non-writable by group/other, no setuid/setgid)
   into its own unique private directory, SHA-256 check exact bytes, close
   writer, re-open NOFOLLOW and re-hash final staged bytes, verify device/inode,
   mode/owner/size and final path metadata before exec only that fixed copy
   with empty environment and private cwd.
   Same UID/root remains the trusted administrator boundary; never accept
   a hash asserted by the plugin or exposed UI. Worker artifact signer,
   provenance and distribution admission are outside this candidate.
2. A typed one-use `ReviewedRankPermit` requires explicitly reviewed local
   rank-only capability from the trusted host, exact installed catalogue
   stamp, package/manifest/payload digest, anonymous input digest, actual
   `SnapshotToken` plus aggregate live trust/consent epochs, ceiling and monotonic expiration. An installed/inactive
   record or manifest is NOT user approval. Caller must integrate genuine
   current permission, single owner and cancellation on disable/revocation.
   Reverify installed file + Ed25519/current trust both before and after,
   re-read actual scope/trust/consent after final directory cleanup, discard stale output.
   TrustStore is immutable snapshot: trusted platform owner must supply live
   monotonic revocation/consent epochs atomically and immediately set the
   one-way cancellation on revocation. The candidate cannot infer live trust
   or user approval from the same immutable snapshot. No credentials/labels/IPs.
3. Parent marks inherited nonstdio FDs close-on-exec and sets no-new-privs.
   Worker refuses root/setuid/setgid, capabilities, args or inherited env;
   before receiving any bytes, requires distinct write/read-only IPC pipes on
   stdout/stdin and fd2 only a distinct write pipe or actual /dev/null; lowers CPU/address-space/stack/core/file-size/
   file-descriptor limits and closes inherited handles, sets no-new-privs and
   no dumps. Installs a Linux classic-BPF seccomp **syscall allowlist** with
   TSYNC, architecture check/no x32. Only fd0 read, fd1/2 write, local allocator
   (anonymous nonexecutable memory), signal/runtime bookkeeping, time and
   process exit allowed. No path/open/socket/exec/clone/fork/dup/io_uring,
   ptrace, privileges or filesystem/network descriptor acquisition. No WASI
   or guest host functions independently. Any sandbox/limit failure exits
   before ready marker; parent does not send plugin or input.
4. Supervisor uses nonblocking pipes and monotonic deadline/cancellation
   through spawn, ready handshake, bounded stdin, exact EOF, bounded stdout
   and wait. At most one in flight per supervisor. No background threads or
   polling when idle. On timeout, cancellation, overflow, malformed worker
   or failure, kill and reap child; don't delete the staged private directory
   if cleanup uncertain. Receipt contains validated permutation only. No
   guest output is interpreted as a command, policy, persisted state or
   user-facing untrusted diagnostic.
5. Worker frame format is private and versioned; exactly 8-byte request magic,
   fixed-width LE ceilings/lengths, bounded canonical signed manifest bytes,
   2MiB module, ≤64KiB reviewed rank input, exact EOF. This framing is NOT
   a signature proof; parent obtains bytes only from actual verified installed
   artifact. Worker independently revalidates rank contract/hash, runs fresh
   Wasmi store/module/instance, returns finite status/metrics/typed permutation.
   Parent reap success + output schema/ceiling/scope/grant checked again.
   No protocol/process selection is exposed to the guest.

## Tests and remaining limits

The Linux probe must actually deny harmless local open(/dev/null), socket
creation (no connection), nonexistent execve and new fd requests. Synthetic
transport helpers use fixed test-only local executables (not a production
command API) to prove wall-deadline/cancellation, bounded read/write and real
reap. Integration tests create test-only Ed25519 signed rank fixture, install
it in private store, verify worker digest, run actual worker and reject stale
scope/revoked trust. No real subscription, network probe or privileged action.

OS rlimits/seccomp and Wasmi fuel/complier checks are defense in depth;
not a general-purpose sandbox for arbitrary native executables. Linux dynamic
loader startup is trusted worker code from independently verified artifact,
before any plugin frame. Kernel/OOM/uninterruptible disk failures can still
affect host staging/spawn; only bounded, owner-controlled regular files are
used. No claim hard wall preemption of an uninterruptible kernel call. Same UID
and root are trusted. On failure to confirm reap, stop and preserve only own
staged directory. Native OS isolation on ARM64, Windows/macOS, Android/iOS,
container variants and actual device power/performance requires separate tests;
do not enable based solely on an rlib or synthetic unit test.

Suggested CI of exact locked sources: default
`cargo test --locked --offline`; separately
`cargo test --locked --offline --features worker,supervisor` on actual Linux
unprivileged native architecture with Python3 and /bin/sleep used only by
synthetic transport tests. Build release worker only
`cargo build --release --locked --offline --no-default-features --features worker --bin lxseek-plugin-worker`.
Build supervisor only
`cargo build --release --locked --offline --no-default-features --features supervisor --lib`;
check normal graph excludes Wasmi and any dev fixture. Cross-build architectures
without claiming execution. Pin lock and report real artifact sizes. Do not
ship test fixture keys, dev WASM/text parser, public unverified endpoints,
worker sandbox probe test binary or a new core dependency.
A successful library test does not prove hard preemption of D-state tasks;
owner must retain poison state until confirmed exact cleanup and prevent
replacement supervisor/job until independent verified OS cleanup.

### Production activation prerequisites after the unwind fix

The unique private stage is now RAII-owned across normal returns, errors and
Rust panic unwind. Child ownership drops first; an unknown reap retains both
the exact handle and stage and keeps the supervisor poisoned. A confirmed reap
allows cleanup. The trusted owner must not drop/recreate a poisoned supervisor
or treat cancellation as a reap receipt. Panic abort, OOM, SIGKILL, owner
process death, uninterruptible disk/syscall failure and compromised native
worker are not solved by Rust Drop; production requires externally supervised
worker process-group/cgroup or equivalent OS ownership, bounded cleanup and
verified eventual reaping. No new job after unknown state until independently
confirmed cleanup.

The signed worker digest and copied file identity are verified, but same UID or
root who can modify the trusted private installation or process are outside this
candidate's threat model. Real platform authorization must enforce a dedicated
unprivileged owner, immutable trusted worker artifact, genuine user-approved
capability, current installation/signature and revocation/consent epochs, exact
profile/owner token and one-way cancellation. Recheck live fence again when the
owner consumes the result. A plugin is never permitted arbitrary executable
path, command/arguments, filesystem/network/system/root actions or direct
configuration changes, even if signature and package match. Optional host
execution remains disabled until actual native isolation, ownership/revocation,
resource limits and lifecycle acceptance on each advertised platform.

### Initial native test receipt (not an installation claim)

The exact manifest-bound, kind/ABI-pinned, RAII-hardened candidate was built
and tested with Rust 1.100.1 on Linux x86_64, kernel 6.18.64, UID 1000,
zero inheritable/permitted/effective capabilities: 15/15 Debug and 15/15
Release execution tests passed (including real signed synthetic installation,
worker seccomp, child reap/poison/unwind tests). The separate package library
passed 25/25 tests in both configurations. fmt and strict Clippy passed.
Worker-only Release ELF: 1,814,048 bytes, SHA256
`28e06bc9c4e0a05781fc3e0458c7659865ba3b1f35fd11cb43d458a1370d1637`;
raw DEFLATE level 9 payload 716,132 bytes (not a complete package or memory
measurement). DT_NEEDED was libc.so.6 and libgcc_s.so.1. The actual supervisor
normal/build graph had 42 identities and no Wasmi/WASI/JIT/text parser.

The manual-only `.github/workflows/rust-plugin-linux-execution-check.yaml`
repeats native non-root tests on Linux amd64/arm64, verifies explicit test
receipts, worker-only ELF/size and supervisor graph; it uploads only text
receipts, not executables. This CI candidate has not yet run on Linux arm64.
No Android linkage, default enablement, installable host or platform-wide
sandbox claim follows from the Linux amd64 evidence.
