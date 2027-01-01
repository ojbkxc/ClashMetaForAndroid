# Desktop login launch is not headless startup registration

Audit baseline 04f8261. The desktop app already has a separate
`--service` mode, native Windows/macOS tray and local loopback management UI.
The Windows desktop helper touches a fixed HKCU Run value (not Task Scheduler
or a boot service). Linux desktop uses a fixed XDG autostart entry. Both
describe user graphical login, not machine boot, service launch, or actual
proxy readiness. Current desktop observers are legacy existence/type
checks, not authenticated complete manager readback; this fix does not
upgrade those observations, install ownership or native permission policy.

Previously `/api/state` and `POST /api/autostart` in headless mode reused
those graphical login adapters. They could show a desktop artifact as the
service's state, or mutate it from the service page. Now headless mode
returns unsupported + unknown (`enabled: null`) without inspecting
desktop launch artifacts; both enable and disable requests are refused
before they can reach the desktop adapter. UI shows an unavailable
service-registration control, not Off. Desktop label says login startup,
and success feedback requires matching the returned desktop state.

`--service` still runs the same local management service. The existing
`auto_start_core` preference remains distinct from OS registration. The
product goal is default startup preference On with explicit authorization,
a verified valid configuration and owner, but changing the legacy preference
default from false would silently change existing installations. This patch
does not set it, register a service, activate a startup program, weaken
authorization, change user configuration or start a proxy.

## Future native prerequisites

- Windows AMD64/ARM64: desktop login and a headless boot task/service
  require separate exact native adapters, ordinary local principal, signed
  target and process/token identity. Do not confuse HKCU Run existence with
  automatic proxy startup. No elevation or automatic fallback to a
  system-wide task/service. Real OS readback and correlated journal/CAS
  require the existing host startup contract, not an optimistic checkbox.
- Linux AMD64/ARM64: the printed systemd template is not installation
  evidence; user instance availability and login/linger are independent
  of machine boot. A headless deployment requires verified user-manager
  identity, unit, executable, activation scope and actual owner. Do not
  automatically enable lingering, install a system service, use root or
  treat one user's XDG desktop entry as a service registration.
- See ../rust-host-autostart/NATIVE-ADAPTER-FEASIBILITY.md,
  ../rust-host-autostart-observer/README.md and
  ../rust-host-autostart-journal/README.md for the existing bounded
  descriptor/observation/journal candidates; they are not live OS adapters.
- Optional plugin host remains independent and not loaded by either startup
  path; no WASM runtime, plugin installation, or execution is added here.

`cargo test --manifest-path platform/rust-desktop-app/Cargo.toml
headless_never_mutates_desktop_login_startup_registration` exercises the
existing local test server, requests both enable/disable, and checks that
service registration stays unknown and the independent preference unchanged.
`node --test platform/rust-desktop-app/ui/desktop-telemetry.test.cjs`
exercises the production UI handlers with synthetic DOM and local responses,
not an actual browser or OS manager. No real registration, boot, privileged
operation or plugin execution is needed for either check.
