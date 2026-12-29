# Native host startup adapter: implementation boundary (read-only audit)

Audited repository baseline `c442f6bd4a4a7cb2f147dba22f5d3b9907d51186`,
the pure startup descriptor candidate, and primary operating-system API
documentation. No native manager APIs were called, no service registration,
OS change, permission request, new proxy runtime, launch or boot test was
performed. This is a design and acceptance boundary for the *next* candidate,
not an announcement of platform support.

## Current code: what can be reused and what cannot

- `platform/rust-host/src/journal.rs:59–79,109–132,183–249,253–324`
  already uses one durable owner, transaction CAS and journaled effect
  attempts. `Record` knows engine `Intent`, pending child attempts and
  recovery state, **not** the startup preference/revision, manager
  registration identity, operation receipt, or outstanding registration
  effect. The Linux-only storage implementation uses exclusive file/dir
  locks, no-follow opens, checksum/lock-inode-bound format
  `LXJRNL01` (`journal/format.rs:10,310+`) and fsynced atomic replacement
  (`journal/disk.rs:77–117,211–237`). Registration must become another
  bounded, versioned record in that authority transaction: adopt/migrate
  old data conservatively, preserve Off, retain unresolved effects across
  recovery, do not write secrets or raw manager data, and never reinitialize
  a corrupt/unknown record. A parallel owner or independent best-effort
  preference JSON cannot guarantee these semantics.
- `platform/rust-module-lifecycle/src/lib.rs:110–147`: a new owner only
  inherits an opted-in running desire on a **different actual boot**;
  unexpected same-boot restart or logout/login is not engine auto-resume.
  In addition, the current journal sets `authorized_start=false` on every
  owner claim (`journal.rs:216–219`), and only an explicit fresh UserStart
  sets it (`journal.rs:226–249`); Validate/Launch/Ready journal admissions
  require that bit (`journal.rs:294–312`). Therefore the pure descriptor
  default On cannot be wired to the existing host and advertised as
  working boot reconnection. A future separately reviewed authorization
  receipt for **real new-boot authorized restore**, bound to the previously
  valid configuration and recovered owner, must be implemented; do not
  relax current authorized_start or fabricate a second UserStart.
- `platform/rust-host/src/lib.rs:157–175` and
  `offline_supervisor/linux_worker.rs:32–33`: the current host runtime
  is only the offline validation supervisor, fixed to `-t`, no external
  plugins, and Linux process/socket isolation. It cannot run a real
  proxy or serve as a Windows/macOS managed host. There is no production
  desktop `src/main.rs` launcher in the shared platform crates. Dedicated
  future signed/pinned wrapper(s) need to own actual lifecycle/control
  readiness, not invoke raw Meow from a manager registration.
- `ValidatedLaunch.expected_uid: u32` / `Child.uid: u32` /
  `Child.start_ticks` (`rust-module-lifecycle/src/lib.rs:177–197`) and
  v1 journal encoding (`journal/format.rs:37–49`) reflect the existing
  Unix process owner. Windows requires trusted token user/service SID,
  process handle and process creation identity; never hash a SID to
  a made-up UID or treat a numeric reused PID as the same child.
  Introduce a carefully versioned host process-identity boundary with
  Linux compatibility, native OS evidence and monotonic timing. macOS
  also needs its own exact process/launch identity and boot observation.
  If a trustworthy real boot identity is unavailable on a target,
  starting the control host remains possible but automatic engine
  resume must be unavailable.

**Two different state domains:** OS startup registration On/Off asks
whether the platform will launch this installation's managed host.
The existing lifecycle's Manager state decides whether the running
host may admit engine effects. Do not translate systemd disabled,
SCM DemandStart or a disabled user login task into
`Manager::Disabled` and inadvertently remove manual connection capability.
Conversely, manager enabled, host alive, SCM SERVICE_RUNNING, a PID or
a launchd status cannot attest successful profile load, controller
authentication or connection readiness. The native engine still needs
its real same-owner `ReadyReceipt`.

## Common platform broker prerequisites

1. A trusted local principal explicitly authorizes a visible installation,
   artifact and scope. Default startup preference On remains merely a
   preference until the actual platform grants registration. Allocate a
   stable installation identity and compile/sign/verify the exact reserved
   launcher role. No arbitrary executable, profile location, terminal
   command, caller argv/env or elevated substitution is permitted.
2. The existing owner journal must be able to authorize a control-only
   broker before a network engine exists. Persist preference change
   before external mutation, and a unique operation ID + prior normalized
   readback/expected artifact digest under a bounded owner lock before
   manager calls. On crash, reconcile actual manager state and outstanding
   effects; a lost call receipt or successful return alone is insufficient.
   Do not allow a concurrent GUI or service to claim the same engine owner.
   Only inspect this installation's exact manager namespace and known
   reserved registration names, not unrelated user tasks/processes.
3. The manager may launch a host before registration settles (notably
   macOS RunAtLoad); a concurrently triggered host must respect the
   durable pending/Off fence and single owner. It must remain stopped
   or abandon admission without a valid recovered owner. A control-only
   installation receipt does not begin proxy connection or guarantee
   the host is already running this login.
4. Canonical OS readback is semantic, not raw string round-tripping.
   Parse bounded actual effective properties, explicit/default flags,
   exact paths, principal, triggers/actions, restrictions, ownership,
   signed/pinned executable identity and actual enable state; reject
   unexpected properties/aliases/overrides and manager/principal changes.
   Compare with `Descriptor::from_inspected` only after these proofs.
   Never fill missing fields with the *wanted* configuration. If scope or
   permission prevents complete readback, report Unsupported, Unknown, or
   PermissionRequired. A known manager registration in the other
   supported mode (e.g. user task vs system service) is a conflict for
   the same installation, not permission to overwrite it.
5. Registration operations and the host's durable preference are not
   natively one atomic OS transaction. Use attempt/settlement persistence,
   exact no-late-effect proof, versioned ownership and bounded retries
   only after definitive settlement. For Off, always fence *future engine
   resume admission* by the persisted user's choice even if changing the
   OS switch fails. Report pending/off-not-confirmed; do not lie or
   automatically elevate/repair another manager. Avoid stop/kill of
   arbitrary process, foreign registered item or whole network.

## Native per-platform feasibility

| Target | Real official API readback and blockers | Next implementation slice (not executed) |
|---|---|---|
| Linux user manager | [systemd D-Bus manager interface](https://www.freedesktop.org/software/systemd/man/257/org.freedesktop.systemd1.html) exposes GetUnitFileState and unit properties. Permanent enabled differs from enabled-runtime, linked, masked, static, indirect, generated/transient or invalid. A unit file's WantedBy is not actual enablement. Check exact current user's manager identity, FragmentPath, DropInPaths, NeedDaemonReload and service execution policy against the verified installed unit. Missing readback isn't definite absent. | First, bounded read-only adapter plus offline parse fixtures for the exact managed unit, no live daemon calls. Later an authorized isolated Linux VM verifies manager readback; no user lingering or session changes. Only after file ownership, publication, journal and duplicate guard proof allow one authorized persistent manager registration change. No shell, no force-override, no automatic startup request. |
| Linux system headless | Same D-Bus API in separate system manager/authorization context. A dedicated already provisioned non-root user/UID, group and machine-controlled launcher path are needed. System unit can be masked/overridden by admin; user unit independence can create duplicate actors. Enable/disable methods report changes and can affect more than an owned symlink; see [systemd system interface](https://www.freedesktop.org/software/systemd/man/devel/org.freedesktop.systemd1.html). | Provision unit and user under an independently authorized packaging workflow; verify strict filesystem ownership, effective service fields and exact registration namespace. Do not consume manager API for foreign aliases, unreviewed drop-ins or symlinks; disable only proven own registration, never broad remove/stop. Actual service startup is a later Linux VM capability gate. |
| Windows per-user Task Scheduler | [IRegisteredTask](https://learn.microsoft.com/en-us/windows/win32/api/taskschd/nn-taskschd-iregisteredtask) exposes Definition, XML, Enabled, ACL. Verify exact current host user via native token/user SID and SID type; XML's UserId, InteractiveToken and LeastPrivilege are not by themselves authorization. [RegisterTaskDefinition](https://learn.microsoft.com/en-us/windows/desktop/api/taskschd/nf-taskschd-itaskfolder-registertaskdefinition) and [TASK_CREATION](https://learn.microsoft.com/en-us/windows/desktop/api/taskschd/ne-taskschd-task_creation) differentiate validate-only, create and update; no blind create-or-update. IgnoreNew only protects repeated instances of the *same task*, not service-vs-task duplicate owner. | Windows target-specific COM adapter with local connection/current user, bounded effective-task normalization, read-only expected-name/ACL check and exactly one logon trigger/action. Validate-only plus readback/collision tests in isolated Windows desktop VM; no actual registration here, no passwords, HighestAvailable, boot task, interactive impersonation or remote scheduler. |
| Windows headless SCM | [QUERY_SERVICE_CONFIGW](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/ns-winsvc-query_service_configw) gives actual service type, start type, binary and account; service security/ACL and optional [QueryServiceConfig2](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-queryserviceconfig2w) fields include recovery/trigger/SID/privileges context. [ChangeServiceConfigW](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-changeserviceconfigw) and [ChangeServiceConfig2W](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-changeserviceconfig2w) have distinct effects. Unexpected queued restart/failure-action or trigger is not the declared demand/manual state. [StartServiceCtrlDispatcherW](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-startservicectrldispatcherw) requires actual managed service dispatcher; service status is not our Ready receipt. | Read-only local SCM adapter with least required query rights; verify service binary full path, Authenticode/pin, LocalService account identity, process token/service SID and restricted ACL on configuration/control storage. Dedicated signed service wrapper requires SCM lifecycle events and actual stop settlement; future worker only acts on admitted same-owner lifecycle effect. No raw command-line execution, privileged account fallback or hidden restart. |
| macOS 13+ user LaunchAgent | [SMAppService](https://developer.apple.com/documentation/servicemanagement/smappservice) registers a bundle helper subject to user approval. [Status.requiresApproval](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.enum/requiresapproval?language=objc) can mean consent revoked while record still exists. [Bundle helper migration](https://developer.apple.com/documentation/servicemanagement/updating-helper-executables-from-earlier-versions-of-macos?changes=_4_5&language=objc) requires signed in-bundle LaunchAgent plist and relative BundleProgram. Status alone does not prove loaded code/engine. | Separate native Swift/Objective-C bridge to the signed current user's SMAppService object; read-only status plus signed bundle identity/effective plist/relative verified helper. Refused OS consent requests user action, not a legacy install or LaunchDaemon alternative. Off requires verified unregister/absence for exact current installation; notFound with missing/incorrect bundle identity stays unknown. An actual signed macOS app + native QA required; NetworkExtension/utun authorization is separate. |

No OS adapter dependency (D-Bus, Windows COM/service binding, macOS interop)
has been selected or added here. Those need separately pinned native-source
review, target CI and real OS acceptance, not speculative build dependencies
or a shell adapter. The current product's registration capability must
remain Unsupported on each unimplemented target.

## Minimal implementation milestones

- **P0 host contract transaction:** joint journal format migration/recovery
  with exact persisted preference, registration operation and pending
  settlement. Pure fixtures: default On/no permission; old Off upgrade;
  rollback/crash before/after state publication; competing owner or
  installation; external disabled/deleted/changed registration; late
  receipt; same-boot restart, old boot, user manual Stop. No OS work.
- **P1 Linux read-only:** native user and system manager observations behind
  scope/permission/pin gates, bounded effective descriptor parser and
  ownership/trust tests. A dedicated synthetic fixture/VM can first verify
  absent/foreign/unknown/stale/disabled/runtime-enabled statuses without
  real registration. Do not use current online system manager as a test.
- **P2 native platform read-only:** Windows Task/SCM and macOS signed app
  observations; compile against target SDK and demonstrate verified
  principal/manager identity/permissions/canonical data. No mark On from
  OS family, package metadata, successful syntax checks or mock readback.
- **P3 explicit registration verification:** only in separately approved,
  isolated device/VM with synthetic pinned control-only launcher, reversible
  registration under actual OS grant, own-item cleanup and durable receipts.
  Validate startup defaults, user Off, revocation, machine mode vs user
  namespace, manual start semantics, boot/logon behavior, interrupted
  operations, reinstall/upgrade and crash recovery. Existing VPN core
  remains stopped. Real engine recovery authorization/ready and networking
  follow a different production milestone.

This report is a read-only feasibility conclusion. The preceding source-only
descriptor/CI validations remain useful but do not certify any OS activation.
