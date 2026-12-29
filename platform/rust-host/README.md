# Rust host configuration validation adapter (candidate)

An independent host-side library for the first platform milestone in
[the Rust platform boundary](../../docs/RUST-PLATFORM-BOUNDARY.md) and
[the typed control contract](../rust-control/README.md). It does not link
either engine or Android, expose an API/AI/MCP tool, launch a daemon,
install services, listen on a port, request privilege or change system
network settings. There is no actual engine lifecycle/Ready attestation
yet. Only a short-lived, offline configuration validation child is run.

## Interface and trust boundary

`OperatorSettings` is built by a trusted host provisioning component, with
an **absolute local** Meow binary path, independently verified SHA-256 from
the selected pinned build manifest, and an existing operator-owned private
root. A digest identifies bytes; computing it ad hoc from an attacker-selected
binary is not verification. The ordinary UI/API/AI receives no executable
path, digest override, arguments, environment, URL or command interface.

`TrustedLocalConfig` borrows reviewed local configuration bytes (strict UTF-8,
nonempty ≤8 MiB, no NUL). It is **host-only, not a parser or an attestation**.
For now it must only be constructed after the operator/profile repository
has reviewed the content, especially external resources, includes, script,
module, provider and path references. Upstream `-t` is offline validation,
but may still read local referenced files. This library is not a filesystem
sandbox for arbitrary untrusted YAML and must not be wired directly to a raw
subscription/AI/Web import. A future production importer needs strict config
admission (including file/URL/script restrictions), dedicated OS user and
read-only filesystem isolation. No real subscription credentials are used
in the tests.

`ConfigValidationHost::validate` returns `ValidationReceipt` with version,
actual classification and exit code, observed output **byte count only**,
and monotonic elapsed child time. Zero means the pinned validator accepted
the configuration, one means it rejected the validation (not necessarily
a particular syntax error); other exit/signal is `ProcessFailed`. Timeout,
output-limit and isolation failure cannot be mistaken for success. No raw
stdout/stderr, URL, credentials, paths, configuration content or upstream
error strings enter a receipt. This typed library interface is intended for
a trusted host adapter, not a wire schema. Example (paths/digest supplied by
the trusted operator, not user/AI tool fields):

```rust,ignore
use lxseek_rust_host::{OperatorSettings, PinnedValidationHost, TrustedLocalConfig,
    ConfigValidationHost};

let settings = OperatorSettings::new(
    verified_local_binary_path,
    pinned_manifest_sha256,
    private_owner_directory,
)?;
let host = PinnedValidationHost::new(settings);
let candidate = TrustedLocalConfig::new(reviewed_static_configuration)?;
let receipt = host.validate(candidate)?;
// Valid means "validated offline", NOT "running/connected/Ready".
```

## Linux implementation

- Only little-endian Linux x86_64/aarch64 with 64-bit pointers is implemented;
  other platforms fail closed as `UnsupportedPlatform`. Actual tests are
  x86_64 only; aarch64 Linux and Windows/macOS/Android require independent
  native validation or platform-specific adapters. No unsandboxed fallback.
- Root is canonical, owned by effective uid, exactly 0700; reject symlink
  final paths or ancestors, aliases and ancestors controlled by other users
  or shared-writable non-sticky parents. Trusted uid/root and local
  filesystem integrity remain the host's responsibility. Same-uid/root
  adversaries are outside this isolation boundary.
- Each invocation creates a fresh explicitly 0700 temp directory under
  that root. Open the pinned source with no symlink follow and nonblocking
  flags, require regular sized file ≤128 MiB; copy/hash in one pass to
  the private file and compare exact independently pinned SHA-256 before
  granting owner-only execute (0500). Execute only that copy, not a reopened
  original path. Write private 0600 `config.yaml`. Cleanup attempted on
  every path; cleanup failure reported rather than hidden.
- Fixed argv: `-d <private staging home> -f config.yaml --no-external-plugins -t`;
  private working directory, clear inherited environment, fixed HOME and
  XDG directories, null stdin, piped stdout/stderr. No caller-supplied
  arguments or environment. Do not start a proxy or listen on any endpoint.
- Required pre-exec Linux isolation is fail-closed: close-range CLOEXEC for
  **all inherited fd ≥3**, disable core dumps, `no_new_privs`, architecture-
  checked seccomp filter disallow socket creation, connect/bind/listen/accept,
  sendto/sendmsg/sendmmsg and io_uring; disallow fork/non-thread clone,
  allow normal runtime threads (clone3 reports ENOSYS for libc fallback).
  Tested the actual Meow multithreaded parser, EPERM socket/fork probes, and
  rejection of a deliberately inheritable regular descriptor. This blocks
  outbound/network listeners and normal subprocess spawning during
  validation. It does **not** claim a complete VM/filesystem/syscall sandbox,
  protection from a malicious pinned executable, or unrestricted
  untrusted config evaluation. Missing kernel close_range CLOEXEC/seccomp
  support or inability to launch fails closed; no insecure retry.
- One invocation at a time per host object, no implicit queue. Future
  supervisor still owns global concurrency, authorization and per-user
  resource quotas. Child wall-clock budget 20 seconds; nonblocking pipes,
  combined stdout/stderr cap 64 KiB; discard text, terminate/reap at limit
  or timeout, reject incomplete exit/pipes. On ordinary failures still
  explicitly terminate/reap and surface cleanup failure. The trusted
  local binary copy, disk access and uninterruptible kernel I/O are not
  independently interruptible; this is not a cgroup/whole-process CPU/RSS
  guarantee. No guarantee of forensic erasure on a storage device; real
  secret-bearing profiles need explicit secure-store/recovery policy.

## Tests and integration limitations

```sh
cd platform/rust-host
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
```

The automatic tests compile a synthetic Rust fixture (test-only, not a
production executable) and actually check pin failure, invalid paths,
private permission and ancestor limits, nonregular/oversize files, fixed
argv/environment, denied socket/fork, closed inherited descriptor,
zero/one/abnormal and signal exits, redaction, combined output cap,
20-second timeout, single-flight rejection/recovery and temporary-directory
cleanup. No public endpoint request, listener, genuine proxy node or
credentials are used.

The ignored integration test only accepts the exact previously built pinned
Meow v0.34.1 Linux x86_64 Release artifact SHA-256
`990dffabee8b03994992c3f51073dfefcf394e86c08b249fd47a7b2e470080bc`.
It uses synthetic direct-only valid YAML and malformed YAML. It does not
fetch/build upstream or allow an arbitrary binary substitution. Run the
integration test only with the operator's independently verified copy:

```sh
LXSEEK_TEST_MEOW_PATH=/trusted/local/meow cargo test --locked --test host_validation -- --ignored --exact pinned_upstream_release_valid_and_invalid_configuration --nocapture
```

The development verification also wraps the test in an independent,
already verified network-denial filter. This is a validation receipt only;
actual service startup, TUN, proxy traffic, protocol handshakes, cross-
platform permission and cleanup, crash recovery and platform install/
upgrade are later stages. No production executable or comparable APK
size is produced by this library.

Future Linux daemon may compose this host with `rust-control` for scoped
lifecycle requests, candidate validation, durable last-good profile and
operation journal, permissions and genuine ready/readback. None of those
state transitions, durable journals, OS service permissions, supervisor,
listener, privileged helper, UI, AI control or remote API are implemented
here. Windows/macOS/Android should provide separate audited validators and
platform capabilities instead of calling Linux-specific code or bypassing
the failed isolation check.
