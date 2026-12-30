# Pinned native Meow control-only Linux fixture (candidate)

This is an independent opt-in first **live process** milestone, not a
production desktop/Linux daemon or a data-plane/VPN feature. The original
offline `-t` supervisor and its separately pinned earlier source-built
binary remain unchanged. No default feature, application/Android package,
general profile import, user subscriptions, proxy traffic, TCP/UDP listeners,
TUN, root, system service, autostart, public IPC or remote controller is
introduced.

## Exact engine identity

The test-only native x86_64 and aarch64 fixtures are distinct public official v0.34.1 artifacts from
pinned tagged commit `5ace53975cb654b8d26b7359bbe7390cb2c7ef61`:

* Official GNU Linux x86_64 archive
  `meow-v0.34.1-x86_64-unknown-linux-gnu.tar.gz`, 11,432,991 bytes,
  SHA256 `d67704df941b612aa70fdc93a61bd3dfac850c6d3a6c69ee75f5b7efb0edf7a3`.
* Exact `meow` member, 23,846,056 bytes, SHA256
  `b6973d000b285343db527a0015a75d69203d353218c6a26f34f8bb78142edfca`.

* Official GNU Linux aarch64 archive
  `meow-v0.34.1-aarch64-unknown-linux-gnu.tar.gz`, 10,782,788 bytes,
  SHA256 `59e2fbeea367a99e6312672a2954a2ee11be7c3e8e11594f4489c6727b72c26e`.
  Exact `meow` member, 19,712,152 bytes, SHA256
  `14bcacaf6d761400135dc1a25a2959df177472419d746401b3b443cf6d2d3a96`.
  ELF64 AArch64, machine 183, GNU dynamic loader. Its independent public
  checksum sidecar is 112 bytes, SHA256
  `9a64a52525d2bb92dfc699ef44ed61a45777461b03774d6ab07a3dd6d4c6b608`.

The prior offline validation test's source-built binary
`990dffabee8b03994992c3f51073dfefcf394e86c08b249fd47a7b2e470080bc`
is DIFFERENT from both official artifacts and is not replaced or considered equivalent. The official
archives/sidecars and tag were separately checked. The fixture verifier is
offline and accepts exactly the chosen architecture's pinned archive. The
existing default is amd64; ARM64 requires explicit `--arch arm64`. No auto
detection, implicit download or fallback binary. It checks exact compressed and expanded size/digest, all eight
regular/directory member types, modes, sizes and digests, no hidden/link/
PAX/sparse/trailing data, the chosen native ELF64 machine and exact approved binary.
It writes only the verified binary with a fixed name, complete 0500 bytes
in an explicitly created 0700 owner directory, without overwriting an
existing file. The verifier does not execute it.

## Trusted local host contract

A future native owner/CLI must obtain its own genuine explicit local user
approval before the existing durable UserStart intent. This fixture only
exposes trusted library methods; no public API or automatic dispatch.
It accepts only the existing authoritative `Lifecycle` tickets and actual
locked `HostJournal`, matching owner, durable intent, explicit admitted
command and exact journal receipt. A dedicated private canonical staging
directory has its own exclusive nonblocking flock, also checked by inode
before effects; no different journal may launch into that root concurrently.
Only the fixed reviewed synthetic profile and exact official digest selected
at compile time by the native architecture are allowed. An opposite-architecture
or old source-build digest is explicitly rejected. Ordinary non-root real/effective
identity and zero process capabilities required.

1. Fresh claim and actual recovery are mandatory. Only a clean dedicated
   stage and empty previous pending-attempt set allow this fixture to
   attest clean recovery. Old unknown/pending effects or residual private
   files require recovery; never guess a PID, signal unrelated processes,
   adopt old controller readiness or automatically replay an operation.
2. The actual explicit UserStart (resume=false) is durably committed, then the
   fixed config is preflight-tested using the existing isolated `meow -t`
   validation. This is not the runtime proof.
3. Admit exact Launch, persist attempt before effects, copy/hash the
   independently verified engine, reverify staged inode/digest, stage the
   fixed config and random per-stage private secret file. Fixed CLI argv:
   `-d <owned stage> -f config.yaml --no-external-plugins --ext-ctl-unix
   <owned stage>/api.sock --secret-file <owned stage>/api.key`.
   No arbitrary args, scripts, executable callbacks, remote host/port,
   username/secret in argv, inherited socket or environment.
4. A separate Linux BPF filter permits AF_UNIX socket creation for the local
   controller only; IP socket creation, outbound connect, process
   creation except Tokio threads, and io_uring denied. Existing offline
   no-socket filter unchanged. Pinned engine + fixed config are trusted;
   this is not a general filesystem sandbox for untrusted code. Unix socket
   path is length-checked, private and non-TCP. No IP interfaces, DNS
   interception, firewall or platform route modifications.
5. Verify actual direct child/pidfd, start ticks, UID and staged executable
   inode. Before sending the private controller secret on a Unix connection,
   verify kernel SO_PEERCRED exact child UID/PID/GID and check the actual
   process again. Absent/incorrect authorization must yield 401; correct
   auth must read pinned `/version`, relevant live `/configs` flags/ports/TUN,
   exactly one enabled MATCH REJECT rule, zero listeners. Bounded
   nonblocking local HTTP and exact fixed on-disk config readback; no
   arbitrary controller request, secret disclosure or raw response retained.
   The stage-only secret file is removed after first verified readback.
6. The result is **ControlOnlyReceipt**, not a generic ReadyReceipt:
   upstream `/configs` is a projection, not full effective profile
   attestation. Lifecycle remains AwaitingReady, no public ControlState
   Ready or VPN/connected claim. On-demand status rechecks actual process
   and authenticated control projection. Caller must explicitly stop/clean
   the exact child within its original readiness window, or drive a failure/
   timeout cleanup through the current lifecycle.
7. No forgotten indefinite daemon: a fixed at-most-20s child safety watchdog
   uses only the exact duplicated pidfd; stop uses exact current Cleanup,
   bounded graceful SIGTERM then safety SIGKILL, reaps that exact direct
   child and removes only its private stage before settlement. Actual
   terminal effects reconcile through the existing journal. Any uncertain
   cleanup/failed persistence or owner drop blocks fresh recovery; no
   blanket PID cleanup or pretend stopped. Owner-drop protection and
   deadlines cannot make uninterruptible kernel I/O or hard process death
   an absolute recovery guarantee.

## Explicit fixture tests

Run pinned Rust 1.100.1 on ordinary UID with zero capabilities. The fixture
feature is disabled by default. Run the old default suite unchanged, then
the opt-in local kernel controls before using the official binary:
```sh
cd platform/rust-host
cargo +1.100.1 test --locked --offline -- --test-threads=1
cargo +1.100.1 test --locked --offline --features control-fixture -- --test-threads=1
```
The opt-in tests check actual Linux AF_UNIX server acceptance/AF_INET and
outbound-connect denial, real pidfd watchdog termination and bounded HTTP/
projection validation. For a separately authorized official native test
fixture only, after verifying the matching archive with
`tools/verify_meow_control_fixture.py` against the above exact digest and explicit `--arch amd64` or `--arch arm64`:

```sh
LXSEEK_TEST_MEOW_CONTROL_FIXTURE_PATH=/absolute/private/meow-control-fixture \
cargo +1.100.1 test --locked --offline --features control-fixture-pinned-engine \
  -- --test-threads=1
```
The actual tests require exact approved file bytes, explicit fixture owner
claim and durable synthetic start, actual live private authenticated
readback, duplicate admission refusal, same owner exact stop and clean
restart, wrong source bytes rejected, and unknown prior launch recovery
blocked. They use no real account/credentials/node/subscription and no
IP/network probe. Test-only owner IDs are not production credentials.
Report actual passed/failed/unsupported cases separately from source review.
This is not proof of general production Linux VPN or future cross-platform
service lifecycle; those remain gated on real platform authority, isolation,
representative configurations and exact data-plane readiness receipts.

## Local verification and explicit native CI gate

On the non-root Linux amd64 development computer, pinned Rust 1.100.1
actual locked check, fmt and strict Clippy passed for default,
`control-fixture` and `control-fixture-pinned-engine`. The old default
test suite passed 24/24 (one existing independently pinned source-built
engine test intentionally remains ignored). The three new independent
synthetic process tests passed: exact bounded HTTP parser, JSON projection
rejecting a version-only assertion, and the real pidfd watchdog's own
child termination.

The original 23 lock identities were all preserved in a 34-identity
expanded lock. On both Linux amd64 and arm64 target-resolved default
Cargo graphs the original 19 package/version/feature rows are identical
with no default `serde_json`; only the explicitly opt-in fixture
links pinned serde_json 1.0.157 and its dependency closure.

The official release archive and 111-byte published checksum sidecar
were freshly downloaded from the public release page and independently
hash-verified. Strict verifier tests passed 3/3 and it produced the exact
separately pinned 0500 binary of 23,846,056 bytes, SHA-256
`b6973d000b285343db527a0015a75d69203d353218c6a26f34f8bb78142edfca`.
These are integrity checks, not a release signature attestation or proof
of equivalence to the old source-built 990dff binary.

**Actual Unix runtime is blocked on the development computer:** the
real Unix-only kernel test failed while waiting for the child endpoint;
an independent ordinary UID 1000, zero-capability local probe returned
EPERM at AF_UNIX socket creation, before bind. No bypass was attempted.
The Release official fixture test harness compiled and listed both
actual control-only tests, but the official engine was never started or
executed. No control readback, Ready state, data-plane or VPN
functionality is claimed by this local verification.

The separate manual `meow-control-fixture-check.yaml` requires a native
ordinary-user Linux amd64 runner, pinned toolchain, exact default and
opt-in graph/lock checks, old offline tests, synthetic process tests and
the real Unix-only socket acceptance/denial gate. Only then does it
verify the separately pinned public archive and run the two actual
authenticated private control-only tests. An actual successful
control-only readback/clean stop/restart receipt is distinct from Ready:
the report explicitly keeps `lifecycle_ready=false`,
`data_plane_verified=false`, no live VPN, no publication, and no
production default. Logs and redacted receipts only; no engine binary,
secrets, fixture configs or test executable are retained as CI assets.
The workflow now has an explicit `architecture` choice (default amd64 keeps
the original job's selection). ARM64 must use the native GitHub-hosted
ARM64 GNU Linux runner, native compiler/host and matching uname; it is not
a cross-build or emulated execution. Both architecture selections retain
the exact lock/default and optional graph gates and require actual native
cross-architecture/old-pin rejection, Unix-only isolation and both
authenticated control tests before emitting a control-only receipt. The
ARM64 official archive was separately statically verified in memory at
its exact compressed size/digest, all eight member identities and native
ELF machine; the shared verifier passed 4/4 synthetic tests and actually
rejected both real archives when selected for the opposite architecture.
There was no ARM64 execution, publication or production readiness proof
in that verification. A native runner must pass the real tests; failure
or an unsupported kernel remains a failed gate, not a synthetic receipt.

## Optional native foreground CLI candidate

An explicit build only, using the same existing native control fixture and
exact pinned official binary, without changing the default Cargo features
or Android package:

```sh
cargo build --release --locked --offline --features control-fixture-cli --bin lxseek-control-fixture
target/release/lxseek-control-fixture --engine ABS_VERIFIED_BINARY --workspace ABS_EMPTY_PRIVATE_DIR
```

This is not a production proxy or a service. Only the existing fixed
MATCH REJECT configuration and private authenticated control projection
are exercised. The engine file must be the exact native 0500 file under
the private canonical directory created by the existing official archive
verifier; there is no digest override, fetch, arbitrary config or arguments.
The caller supplies a fresh empty canonical 0700 directory, at most 72
path bytes, for this single exercise. The CLI verifies ordinary identity,
opens the real controlling foreground terminal, checks the pin and acquires
a read-only nonblocking workspace lock before prompting. A fresh random
30-second exact confirmation from that terminal is required; no piped
approval or --yes. No workspace files are written until approval and a
second exact pin/root verification. It writes only fixed new staging and
journal subdirectories; retains the journal even on success and never
automatically deletes or reuses an old workspace. A new explicit exercise
requires a new dedicated empty directory, not repair/replay of the previous
one. Same-UID hostile filesystem modifications remain outside the host
isolation boundary; unknown or mismatching identity fails closed.

This CLI and the real native test helper use the same durable claim and
intent-change code, existing lifecycle, existing authenticated control
verification and exact child termination. It never calls Ready or
authorizes boot resume; the original child safety watchdog and parent-death
protection are unchanged. Success is only the actual verified control
projection followed by the exact durable UserStop, child cleanup, matching
current stopped journal with no pending attempts and empty staging. Errors
are bounded redacted categories: usage 2, denied/no foreground terminal 3,
unavailable/invalid pin or path 4, uncertain/recovery needed 6, definitive
stopped without control proof 7. Only exit 0 emits the bounded success
receipt with control_only_verified and stopped true; lifecycle_ready and
data_plane_verified remain false. Failed or abruptly interrupted exercise
retains evidence; no unsupported cleanup, restart, privilege, or unrelated
PID fallback.

The new bounded PTY acceptance fixture must be run separately on each
ordinary native GNU Linux architecture using the already validated
architecture-specific official artifact and isolation gates:

```sh
python3 tests/control_fixture_cli_pty.py ABS_VERIFIED_BINARY
```

It checks real no-terminal/denied confirmation/wrong pin rejection before
any workspace writes, then explicit terminal authorization, real control
and clean stop. The local development environment is restricted: only
compilation and non-engine CLI tests may be run there. A native PTY
success/official fixture receipt must come from an actual suitable
native runner; no default activation, distribution, or production service
is claimed.
