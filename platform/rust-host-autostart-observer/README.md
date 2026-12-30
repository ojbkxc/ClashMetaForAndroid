# Linux startup manager observation (read-only contract candidate)

This separate source-only crate implements the typed **reducer and bounded
read interface** for a future host-local systemd inspection. It does not ship
a D-Bus client, discover arbitrary services, run system commands, access a
live systemd manager, start or register anything, use root, or alter the
authoritative host journal. It is not an authorization, settlement receipt,
process owner, engine Ready state, or UI/backend wire API. The real observer
and Linux distribution qualification remain outstanding.

## Evidence acquisition contract

The future authenticated native host (never a UI/API payload) supplies
`ReadOnlyManager`. The target unit is the fixed product service name; its
single expected manager is derived from trusted installation policy and
`Scope` from the actual current lifecycle/owner and preference record. For
user mode verify the current ordinary user's local manager, expected UID,
boot identity and unique manager connection instance; for system mode verify
the real system manager and peer identity, not a user-supplied bus endpoint.
No automatic fallback to another user, system scope or privileged access.

Use the documented read-only interfaces in
[org.freedesktop.systemd1](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.systemd1.html)
and the state distinctions in
[systemctl](https://www.freedesktop.org/software/systemd/man/latest/systemctl.html):

1. Actual `Manager.GetUnitFileState` and a bounded exact inventory
   (`ListUnitFilesByPatterns` plus trusted source/search-path inspection).
   Do not use `is-enabled` exit status as durable enablement: static, alias,
   generated, transient and runtime-only states are distinct. Only exact
   persistent enabled + matching persistent activation topology or exact
   disabled + verified no activation links qualify. Authentication errors,
   unsupported schema, no user manager, inaccessible directories, timeout
   and masked/runtime/unknown states cannot be reported as durable Off.
2. `Manager.GetUnit` and `Properties.GetAll` on the existing Unit/Service
   object when loaded. Do **not** call LoadUnit to fill in a missing live
   object. Check actual Unit Id/Names, FragmentPath/SourcePath/DropInPaths,
   LoadState, NeedDaemonReload, UnitFileState, relevant dependency/trigger
   graph; Service Type, ExecStart/ExecStartEx resolved executable, argv and
   flags; all additional start/reload/stop actions, Restart,
   NoNewPrivileges, TimeoutStopUSec, User/Group/DynamicUser, environment,
   credentials, permission/security overrides and implicit dependencies.
   Treat unrecognized or unavailable significant fields as incomplete.
   Exact installed but unloaded unit is **Unknown**, not Off or changed
   by loading it for convenience. For headless mode independently verify
   pre-provisioned dedicated non-root account/group; user mode independently
   verifies actual normal user's manager and no privilege override.
3. Read actual winning canonical fragment bytes independently of expected
   template. Secure descriptor-based bounded reads, file and ancestor
   ownership/ACL, path/alias/symlink integrity and launcher bytes/role/pin
   must be independently verified. Exact canonical source is deliberately
   required in this first narrow candidate, even semantically equivalent
   locally edited units are refused pending review. An expected descriptor
   echo is not evidence.
4. Inspect actual persistent/runtime activation symlink/dependency topology:
   user manager exact default.target or system exact multi-user.target,
   no other aliases, socket/timer/path, unexpected dependency or alternate
   activation. Inventory the relevant installation namespace(s) and ensure
   no second product-managed launcher. Normal activation is a manager
   startup, not a guarantee of login/boot execution or process readiness.
   Never inspect other user accounts without authority or extend privileges;
   insufficient coverage means Unknown. Mere absent loaded object, or a
   process being stopped, is not proof of registration absence. Exact
   absence requires both manager states and verified bounded inventory of
   effective search paths plus no product activation/alternate instance.
5. Tie both bounded samples to the same current owner scope and expected
   manager connection/boot instance. The collector must observe relevant
   changes/reloads, source/links and connection invalidation, and supply
   a trustworthy stability barrier. Two equal snapshots alone cannot
   exclude ABA, especially unmanaged filesystem changes; notifications
   alone do not establish global atomicity. Where a native barrier cannot
   give positive coverage, leave `stable_read_barrier=Unknown`.
   Record host monotonic capture timestamps, strictly increasing host
   sequences and native change epoch. Scope/CAS must be checked again by
   the authoritative host before publishing this point-in-time result;
   use the real domain freshness and external mutation fence for any
   later action. This candidate never produces mutation permission or
   a correlated operation settlement receipt.

`read_snapshot` performs at most two calls, always the same exact
namespace/scope. Failure returns Unknown immediately; another manager is
never queried. A positive pair retains the newer sequence, but reports
the older sample time so downstream freshness and post-operation settlement
checks apply to all contributing evidence. A later sample must not refresh
an earlier one.
The actual native adapter must bound IO/cancellation and
payload cardinality before decoding/allocation (goal <=2s total; two
sample times <=2s apart, oldest sample <=15s old); the reducer also rejects
oversized fragment/path/vector data, stale replay, owner changes, future
clock, changed read content or incomplete audit. Neither a pure capture
constructor nor synthetic proof enum attests a real OS fact. No field
defaults to `Exact`. Failed reads cannot be promoted to a successful
absence. Only accepted actual source+pin+effective state can construct
the existing `Descriptor::from_inspected` and a read-only `Registration`
result. No Capability::Authorized, operation ID, or ready receipt is
created. Raw paths, source content, manager identity and argv are not
logged, persisted or serialized; only the later guarded display can
project non-sensitive state.

## Verification and outstanding risk

Rust 1.100.1 fixture-only tests exercise exact known user/system sources
with and without persistent enablement, absence, runtime/static/alias/
masked/unknown states, dependency/alternate-scope conflict, source/argv/
privilege/pin/extra actions drift, stale or changed manager/owner/scope/
time, bounded reads, mocked permission/transport errors and no namespace
fallback. The source strings are independent predetermined fixture
strings, not copies generated from the expected descriptor during tests.

```sh
cargo fmt --all -- --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo test --locked --offline --release
cargo build --locked --offline --release
```

11/11 Debug and 11/11 Release (including oldest-evidence expiration and
post-admission readback regression tests), zero ignored, strict Clippy, fmt and Release build
passed in an offline Linux host environment. No verified native D-Bus
decode, actual OS inspection, real file provenance, actual stability
barrier, launch, permission, logon, boot, registration, OS mutation,
journal migration or device behavior was tested. Those require a separately
reviewed read-only OS implementation and a controlled native acceptance
plan; production remains unwired and unsupported.
