# Optional Wasmi interpreter candidate (isolated, not linked into the APK)

This is the first bounded **rank hint** algorithm slice of Core1V1. It is not an
installed plugin manager, signature verifier, AIGX connector, desktop daemon,
Android feature, or production sandbox. Do not add it to Go, Meow, Android
Gradle/JNI, the proxy data plane, or base platform service dependencies.
Current base application functionality remains available with no plugin.

## Dependency and ABI

- Pin Wasmi 2.0.6 (official annotated v2.0.6 tag
  d07f02f7d10c5097ceb90e01fb8cf54a207b58a4 at commit
  73043945031ca07ab283bcad9d0d45c0c01cb4c7), MIT/Apache-2.0. Use explicit
  stable/std/validate/extra-checks/portable-dispatch; default features off.
  No WASI, JIT, WAT parser, memory64, networking dependency or guest host
  function in production runtime. WAT 1.228.0 is a test-only fixture
  dependency; do not ship the dev graph. Record exact Cargo.lock, audit and
  third-party notices before any distribution.
- Shared optional contract crate defines canonical manifest, capability
  negotiation, RankHintInput/Output and Ceilings. No duplicate parser or
  different guest ABI. Guest Core1V1 exports exactly `memory` (one Wasm32
  bounded standard page memory with explicit maximum) and
  `lxseek_transform(i32 input_ptr, i32 input_len, i32 output_ptr,
  i32 output_cap) -> i32 output_len`. Binary Wasm only, no imports or start.
- Host appends two disjoint 64KiB pages after the guest's initial memory, not
  over data/global/stack addresses. Guest may touch only its own linear memory.
  The host trusts no guest pointer, reads at most a fixed output page and checks
  positive length, exact bound and typed permutation of current anonymous rows.
  Guest negative/zero, missing/duplicate/extra IDs, unknown properties and
  malformed UTF-8/JSON reject. No user labels, raw connection IDs, URLs, IPs,
  tokens, credentials, source config, file path, authority or control API.
- The manifest and negotiated offer are eligibility, **not** signature/admission
  or live permission. A trusted optional platform supervisor must independently
  authenticate the exact payload and signer, installed revision, current scope,
  authorization and revocation, keep an invocation lease, and discard stale
  receipts. The runtime rechecks binary header, exact manifest length/hash,
  enabled rank capability and ceiling intersection; it does not trust guest
  metadata or permit arbitrary writes. There is no root/network configuration
  effect and no implicit change to a displayed or persisted ranking.

## Resource and isolation boundary

Per call: new engine/module/store/instance, no persistent guest memory,
eager validated compilation, strict Wasmi compilation limits, enabled fuel,
one instance/memory, bounded tables, 64 recursion depth and 512KiB value stack.
Limit to 2MiB signed module bytes; input/output each <=64KiB; memory <=256
standard pages (16MiB total includes both appended ABI pages); local fuel <=10M
and whole invocation wall request <=5s, further intersected with manifest and
host offer. Integer-only first rank capability, no floats, multi-memory,
custom page size, memory64 or tail-call. Wasmi trap/error messages are never
returned to UI, only stable error code. No polls while idle or hidden; one
explicit user task at a time, no plugin heap kept warm.

**Fuel limits Wasm execution, not all parsing/translation CPU or allocator RSS.**
The library's elapsed checks reject late responses but cannot preempt a native
interpreter fault or compilation stall. A production caller MUST run this
module in a dedicated unprivileged, one-shot worker process and enforce the
wall deadline externally, not simply spawn a cancellable thread in the app.
A timed-out or crashed worker cannot alter VPN/routing state.

### Proposed next worker protocol (not implemented here)

1. Trusted installer/host (different component) verifies exact signed pack,
   digest, platform policy, user-approved capability/permissions and live
   revision+revocation. It builds a one-call opaque request envelope; the guest
   never sees signer, user, paths, session secrets or authority IDs. Process
   launch accepts only the independently verified, private installed worker
   executable selected by the host, no guest-supplied path, command/argv,
   environment, network/database handles or arbitrary descriptors.
2. Length-limited fixed byte protocol on private stdin/stdout/IPC, bounded
   verified manifest/module bytes and canonical reviewed rank request; close
   input after one frame, exact header/type/version/lengths/digest/no trailing
   bytes; no interactive or network endpoint. Worker executes one stable
   capability, emits only bounded typed result/error and exits. No guest logs.
   Parent independently validates output against same input/lease and current
   profile, revision, capability and consent; stale/no permission rejects.
3. Keep deadline in parent monotonic clock from **before spawn**; one in-flight
   bounded task, close input/output, real process cancellation/kill/reap on
   timeout/error/uninstall/revocation. Never block app thread. Test malformed
   input/output, bounded pipes, interrupted I/O, process crash/hang/memory kill,
   no orphan workers, stale lease and deterministic fallback.
4. Real platform sandbox must close inherited descriptors and forbid filesystem/
   network/process creation/privilege escalation with system-enforced resource
   limits (native compiler memory/CPU/time, worker count, output, handle count).
   Linux, macOS, Windows and Android optional host require separate verified
   OS supervision and transport. No root module, background service, host APIs
   or interpreter dynamic loading in base APK. Do not infer an OS sandbox from
   Wasmi memory/fuel. If unavailable, feature remains unsupported; no in-process
   fallback. Do not claim product host until platform tests prove it.

## Suggested measured gates

Run Debug/Release unit tests with exact locked dependency graph, Clippy,
production cargo tree without dev/WAT/WASI and architecture-aware optional
library/package measurements. Separate compile cold time and runtime/fuel,
peak process RSS (external supervisor), idle memory, timeout, malicious module
and no-network/files/system API checks. Measure before/after built artifact
bytes for all target hosts; an rlib size is not an installable binary or
Android PSS. Keep base APK/DEX/native inventory unchanged; runtime only exists
when optionally installed in a separately verified worker. No fake success
or automatic control action after failure. No additional code linked to core
until explicit integration gate.
