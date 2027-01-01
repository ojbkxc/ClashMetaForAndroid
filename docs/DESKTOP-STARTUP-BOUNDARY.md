# Desktop startup registration and installer boundary

The desktop app, headless process and local Web manager share one Rust service implementation. Login registration and core startup preference are separate; neither a descriptor nor an installer file proves a running proxy.

| Platform | Existing user registration | Meaning of positive readback | Machine startup |
|---|---|---|---|
| Windows amd64/arm64 | HKCU Run, exact current executable command | Exact bounded REG_SZ descriptor, not StartupApproved policy or OS dispatch | Pending signed installer + SCM service entrypoint running under an explicit service identity |
| macOS amd64/arm64 | Current user's LaunchAgents plist | Exact bounded known descriptor, not launchd disabled policy or a running job | Pending authorized installer + LaunchDaemon/approved service identity and distinct privileged storage |
| Linux amd64/arm64 | User-level systemd registration or desktop login registration | See verified user manager status, existing linger and exact unit readback | User manager boot only when linger already configured; machine-wide service is separate |

On Win/macOS, new desktop login registration requires explicit user action, the default data directory (old descriptors use that directory), a confirmed stopped core and a valid active profile. Removing an owned login registration is possible without a valid profile. The core auto-start preference defaults true for new installations and retains explicit false in existing settings; native profile validation and owner/readiness guards still govern actual start. Existing exact same-path descriptors remain recognized. A relocated executable, unfamiliar descriptor, denied read, oversized or malformed record must not be reported as disabled or overwritten/deleted. Login registration does not start or stop the current process. It does not prove that OS startup policy will dispatch the process at the next login.

## Machine-service prerequisites (not implemented)

- The inspected upstream Meow `387a890e` `crates/meow-app/src/windows_service.rs` demonstrates SCM dispatch, status and stop/shutdown callbacks, but its `meow` service and LocalSystem installer are not this desktop application's authorized management owner. Do not invoke the upstream installer or point SCM at the ordinary `--service` console path. The release-pinned source must be checked separately before reusing any code.
- Windows SCM service entry point, status/control callbacks, a signed elevated installation/repair/uninstall flow, named restricted service identity, protected machine configuration storage and per-user control approval. An ordinary user cannot silently install a machine service; a Run value is not SCM.
- macOS privileged installation or approved system service registration, signed/notarized native artifacts, explicit service identity and protected configuration ownership, verified launchd process identity and lifecycle. A user LaunchAgent is not a LaunchDaemon.
- Before either installer is offered, verify native account permissions, independent control authentication and exact service identity/readback; confirm stop/disconnect and rollback without touching unrelated OS state; preserve the user's preference and do not start an invalid profile. No automatic elevation or installation from the Web UI.
- Shared runtime and Web UI remain the same; service registration is platform-specific. Real Windows/macOS login/reboot tests and signed distribution remain required. No machine service registration is claimed by the current candidate.

Synthetic tests verify descriptor bounds, exact content, unknown/foreign records, denied mutations and inconsistent readback. Windows HKCU and macOS real LaunchAgents are not touched by these tests. Existing desktop profile/start flags remain unchanged; same-user concurrent modifications do not have a cross-process registry CAS and must be verified again, not trusted as permanent. macOS rejects root and verifies current effective UID, directory/file owner and permissions; native ACL/real login acceptance remain separate.
