# Host startup registration descriptors (pure candidate)

This crate is an independent **source-only** next-platform contract. It has no
OS API, process launch, path I/O, installer, scheduler call, network interface,
root operation, Android dependency, WebUI or production entry point. It does
not register, start or stop anything. The existing APK, Magisk candidate,
offline Rust validator and transport behavior are unchanged.

The product's authorized default startup preference is On and can be turned
Off. That is not an OS registration receipt or permission grant. At first run,
show unsupported/pending permission/pending registration as appropriate,
never silently claim auto-start is already active. A platform manager starting
the *future control host* is also not a proxy connection or permission to
reconnect. The existing `rust-module-lifecycle` owns the engine lease,
configuration, explicit engine boot-resume opt-in, cleanup and Ready proof.
The startup preference must not change those semantics: a manually stopped
or unconfigured engine stays stopped. No service starts a real Meow binary
directly from these descriptors. The named managed launcher roles are **future
packaging contracts**, not executables implemented by this crate.

## Platform schemas, capability and explicit disable

| Target | Pure artifact, required real host permission | Observed On/Off and limitations |
| --- | --- | --- |
| Linux user | Typed `lxseek-managed-host.service`, Type=exec, fixed verified launcher path, Restart=no, NoNewPrivileges=yes, user default.target. User/system service namespaces are distinct. | An independently inspected current user manager and its actual enable state are needed. User service begins with user manager activation, normally at login; not a promise of startup before login or survival after logout. Never enable/disable lingering as a side effect. |
| Linux headless system | Same unit basename in system namespace, multi-user.target, **pre-provisioned non-root** dedicated lxseek-host account/group, machine-owned verified launcher path. Requires explicit administrator provisioning; no root helper. | Manager actual enablement and source/effective unit state must agree. On/Off is the manager's enable state; merely writing a unit file with WantedBy does not enable it. Never alter kernel/network, owner accounts or user manager linger. |
| Windows desktop Task Scheduler | Version 1.3 typed Task XML, single logon trigger for exact verified current normal user SID, InteractiveToken, LeastPrivilege, IgnoreNew, visible task, no stored password, no elevated task, fixed executable, no extra action/arguments/automatic restart. | Actual task registration, principal, normalized XML/effective settings and enable switch verified by authorized broker. Off is an explicit disabled registration or verified absence. Interactive logon is not boot or headless service. |
| Windows headless SCM | Typed CreateServiceW-relevant fields only, fixed service name, own-process managed service executable (quoted full path), LocalService account, no injected args. | Native service adapter and machine-provisioned signed/verified executable + ACL needed. Auto / Demand start types distinguish boot auto-start from retaining manual availability. No automatic repair/restart actions, root/LocalSystem or arbitrary credential fallback. |
| macOS >=13 LaunchAgent | Signed app bundle's Contents/Library/LaunchAgents, fixed label, relative BundleProgram helper, RunAtLoad=true, KeepAlive=false; future SMAppService registration. | Actual SMAppService registration/approval and signed bundle proof required. `requiresApproval` is not On; permission revoked alone is not a durable Off. Off requires verified absence after unregister. No LaunchDaemon, legacy install scripts, copying plists to system directories, or privileged helper. |

Official standards used (reviewed primary documentation):

- [systemd.service](https://freedesktop.org/software/systemd/man/latest/systemd.service.html), [systemd.unit Install section](https://www.freedesktop.org/software/systemd/man/latest/systemd.unit), [systemd.special](https://freedesktop.org/software/systemd/man/latest/systemd.special.html), [loginctl user lingering](https://www.freedesktop.org/software/systemd/man/254/loginctl.html). A user-manager default target is distinct from system boot, and unit Install content is not evidence of its effective enablement. Type=exec requires a sufficiently modern systemd.
- [Microsoft Task Scheduler schema](https://learn.microsoft.com/en-us/windows/win32/taskschd/task-scheduler-schema), [LogonTrigger](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskschedulerschema-logontrigger-triggergroup-element), [LogonType](https://learn.microsoft.com/windows/win32/taskschd/taskschedulerschema-logontype-principaltype-element), [RunLevel](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskschedulerschema-runlevel-principaltype-element), [MultipleInstancesPolicy](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskschedulerschema-multipleinstancespolicy-settingstype-element).
- [CreateServiceW](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-createservicew), [QUERY_SERVICE_CONFIGW](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/ns-winsvc-query_service_configw). Native readback must also check service security descriptor, failure actions, delayed/start configuration and exact executable pin as appropriate. A bare process cannot masquerade as an SCM service, which requires a real service dispatcher.
- [Apple SMAppService](https://developer.apple.com/documentation/servicemanagement/smappservice), [updating helper executables](https://developer.apple.com/documentation/servicemanagement/updating-helper-executables-from-earlier-versions-of-macos?changes=_4_5&language=objc), [requiresApproval](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.enum/requiresapproval?language=objc). macOS 13+ uses signed in-bundle helpers and the user's Login Items authorization; a registration call can succeed while additional action is needed.

## Trust boundary and receipt

`Launcher` is a host-only pinned provisioning descriptor: platform,
absolute local path (signed application bundle root on Mac), installation
identity, independently verified digest, and a narrowly validated ordinary
user SID for Windows logon task. This is **not** user/API/AI supplied
arbitrary executable input. Only reserved role names are accepted:
`lxseek-managed-host`, `LxseekManagedHost.exe`,
`LxseekManagedService.exe`, and the fixed macOS bundle-relative helper.
Lexical path validation rejects commands, expansion characters, XML
injection, path traversal, ambiguous Windows drive/UNC/device or reserved
name shapes. It does not prove file trust. The real provisioning broker must
verify signed/pinned bytes and roles, secure canonical local path/ancestor
ACLs, no alias/symlink/reparse attacks, controlled non-root dedicated
principal/UID and Windows SID type/current user or service identity. Local
service data must be isolated and have appropriate same-host service SID/ACL
ownership; never grant access to a foreign user's profile or secrets.
No profiles, account tokens, passwords, arbitrary argv/environment, URLs
or raw OS commands are put into registration files. Debug/Display avoid
disclosing private path/input.

The default preference is separate from OS effective state. Its revision
must be persisted in the existing host's authoritative transaction before
attempting a change; a restored Off cannot silently default back On after
permission failure, reboot or update. `Scope` borrows the authoritative
`Owner` and `Intent` revision plus preference revision and installation ID.
No competing engine owner or process supervision is added.
`resume_policy_allows_consideration` is only a necessary boot-policy
condition, not start authorization: the existing lifecycle still verifies
a new opted-in boot, real process/config/owner/Ready receipts.

An independently authenticated native observer must inspect actual manager
registration and effective source (including user/system namespace, signed
Mac bundle association, OS-enabled state, extra args, drop-ins, action and
trigger count, restart settings, trust/ownership and pin). It must prove
absence or exact manager identity, and prove no duplicated activation
across product installation scopes (e.g. both Windows task and service)
instead of assuming a matching public name names our service. Normalize the
*actual* fields into `Descriptor::from_inspected` before comparing the exact
canonical artifact/pinned path/desire. No unknown settings are silently
discarded. Foreign/conflicting/ambiguous state blocks mutation; never
overwrite an unrelated service/task/agent or make an unauthorized fallback
to elevated scope. Unsupported, permission-required, unknown and pending
states are distinct from verified On/Off. Revoked approval in a registered
Mac agent is not an unregistered agent.

`Plan` uses exact scoped observation, ≤15s monotonic freshness, operation
identity and current desired preference. It is move-only; admission
revalidates current observation/prior scope, permission, exact descriptor
and monotonic time. `Admitted::settle` requires a strictly newer observed
sequence, actual same-scope operation-correlated readback at/after
admission, and definitive settlement with no late mutation possible. The
expected On/Off must actually be observed; failed/unknown operations return
uncertain without automatic retries. A permission prompt or call success
alone is not readback. The real broker must atomically check authorization,
owner generation, preference CAS, unique registration ownership, fresh
readback and durable operation ID under a platform mutation fence, and
cannot retry unresolved effects across crashes. `Registration` evidence is
host-local/non-deserializable; none of the synthetic constructors attest
OS facts. Off must fence future engine start admission even if OS
unregistration failed; report that the OS switch has not settled and
provide the appropriate permission retry, without installing a second
launcher or pretending both states are synchronized.

## Offline tests

```sh
cd platform/rust-host-autostart
cargo test --locked --offline
cargo test --release --locked --offline
cargo build --release --locked --offline
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
```

Local observations with official Rust 1.91.0: Debug and Release pure contract
tests pass; Release build and fmt pass. Strict Clippy on Rust 1.100.1 passes.
Tests cover both preference states, unauthorized/unsupported, old generation,
revision and time regression, wrong/duplicate/extra registration, character/
path/SID/role injection, macOS unregister vs revocation, actual after-readback
correlation, no-op/unsettled receipts and the registration-vs-engine boundary.

The synthetic fixture example emits only descriptor text to stdout. No
registration shell commands are supplied. Actual generated Task On and Off
XML both validated against the XSD extracted from Microsoft's official
Task Scheduler Schema documentation (published XSD bytes SHA-256
`1fd2c98a1eb8e53f0801ec43a3d57cc5a7456776d4973ef2adddf71fa4ceb16a`).
Actual generated Mac plist parsed with Python plistlib and exact expected
values. Actual generated Linux user/system fixture units passed
`systemd-analyze verify --man=no` and user-mode verify on the Linux host;
a **synthetic temporary file** with the reserved launcher name was used
only for executable path syntax validation. No task/service/agent was
installed, invoked, enabled, disabled or started. No Windows/macOS native
execution, registry/SCM, login item grant, machine provisioning, reboot,
logout, failure recovery, actual cross-manager transaction, real readback,
signed desktop wrapper or engine startup was tested. All remain
unsupported pending native adapters, owner-journal wiring and OS QA.

### Native Linux parser CI (source validity only)

The existing startup-contract workflow also builds the same
`synthetic_descriptor` example and runs the bounded native Linux user-unit
parser fixture:

```sh
cargo build --locked --offline --example synthetic_descriptor --target-dir target/startup-parser
python3 tests/native_systemd_parser.py
```

An ordinary user, actual `/usr/bin/systemd-analyze` and an isolated temporary
fixture directory are required (a missing dependency or failed test is not a
positive receipt). The parser reads the generated unit with
`verify --user --man=no --generators=no`; it must accept the original and
reject missing ExecStart or launcher. It must also accept a syntactically
valid but policy-invalid Restart override, illustrating why the separate
strict observer checks are still necessary. The synthetic launcher records
an unexpected invocation in the private fixture; none is intended. No
registration, daemon, user-manager query, install, execution, startup
permission, boot or engine-ready result is obtained. Native parser success
is partial source validation only, not evidence for a complete manager
Capture, Authorized capability or production readiness.
