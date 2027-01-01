# Optional browser host: inert local-preview candidate

Separate from the proxy, management WebView, Android APK and optional
Wasmi business plugin host. **Not a general browser, not a production
plugin host, and not a browser privacy or network-isolation guarantee.**
No source dependency from any existing project.

Only the bundled inert HTML can be rendered, after the user explicitly
runs the separate executable with `--show-local-preview` **from a TTY**
and confirms the displayed scope. No autostart, HTTP server, remote URL
or tab navigation, browser extension installation, permission inheritance,
JavaScript bridge, management tokens, injected initial scripts, arbitrary
file/URL input, native command, downloaded code or WASM execution.
The compiled local grant is consumed once; closing the native window shuts
down its event loop. It has no direct route/test/flow or subscription access.

The Rust pure capability inventory and fixed JSON descriptor are
source-only review metadata, not an existing `PluginManifestV1` package,
signature, OS permission or claim of platform support. Existing plugin
ABI v1 offers rank hint, reviewed status, typed mode/manual-selection drafts
and configured AIGX request declarations; actual Wasmi evaluation is rank
hint only. Arbitrary browser code/HTML and privileges are not offered.
Future optional browser logic should be a separately reviewed typed local
proposal based on bounded explicit input; use the existing signed package,
trust/revocation/ABI check, per-run consent and isolated worker design where
supported. It must not execute in a webpage or receive proxy secrets, and
cannot share a management WebView/context or inject management headers.
The current preview deliberately advertises **guest execution unavailable**.
Any future browser-specific schema needs an explicit version and security
review, not adding unknown fields into canonical v1 manifests.

## Native review

Wry =0.57.4 and Tao =0.37.3 are the exact pins currently in the existing
desktop Cargo.lock, but here are optional dependencies behind a separate
native-viewer build. Wry uses platform system WebView; no new browser engine.
The native candidate builds with fresh preview view, JavaScript disabled,
incognito requested, permission requests refused, download/new-window
callbacks refused, exact about:blank-only navigation, no IPC or WebView
context sharing. Wry's incognito, permission/clipboard coverage and proxy
configuration vary by platform/version; **contract denies page capabilities,
not a verified OS storage/network sandbox**. No external or untrusted
page is loaded, no forms/scripts, no OS proxy settings consulted or changed.
System WebView background operations are not claimed absent. Native tests
must still verify runtime behavior and per-platform isolation before any
external navigation/extension host. Android/iOS/HarmonyOS are not built
by this candidate; Windows/Linux/macOS AMD64/ARM64 are compile candidates,
not verified products.

Primary references:
- Wry 0.57.4 `src/lib.rs`: https://github.com/tauri-apps/wry/blob/wry-v0.57.4/src/lib.rs
- Wry 0.57.4 permission coverage: https://github.com/tauri-apps/wry/blob/wry-v0.57.4/src/permissions.rs
- Tao 0.37.3 event loop: https://github.com/tauri-apps/tao/blob/tao-v0.37.3/src/event_loop.rs

## Verification

From repository root, pure Rust (requires compiler, no Cargo deps):
```sh
rustc --edition=2021 --test platform/rust-browser-preview/src/lib.rs -o /tmp/browser-preview-contract
/tmp/browser-preview-contract
python3 -B platform/rust-browser-preview/tests/test_inert_fixture.py
```
Actual optional browser fixture (dedicated disposable environment with
Playwright/Chromium and supported Chromium sandbox):
```sh
python3 -B platform/rust-browser-preview/tests/browser_fixture.py
```
It intercepts/aborts every attempted request and checks that the browser
CSP blocks a synthetic script and connection before network interception.
This validates Chromium document handling only, not Wry backend behavior.

The independent native Cargo.lock is included in the build candidate and is
verified by its exact SHA-256 before use. Native dependencies must be fetched
from the reviewed lock in a writable test checkout with platform packages.
```sh
cargo fetch --locked --manifest-path platform/rust-browser-preview/Cargo.toml
cargo build --locked --offline --manifest-path platform/rust-browser-preview/Cargo.toml --features native-viewer
```
Then run only the native preview interactively on a disposable desktop and
verify no new-window/download or native calls, no external URL loads,
no management data or unexpected network activity. Do not enable any
production permissions based on these preview tests.

Status: independent source candidate only; not installed or released.


## Independent, explicitly selected HTTPS-origin viewer (next candidate)

The local inert preview above remains unchanged. New separate binary
`lxseek-browser-origin` is an opt-in **single-window top-level navigation
prototype**, never automatically launched. Only `--open-origin` and
foreground TTY permit entering a canonical user-selected HTTPS origin.
Reject credentials, non-HTTPS, arbitrary initial path/query/fragment,
noncanonical authority and ambiguous URL syntax; show the exact origin and
ordinary webpage JavaScript choice (default off), then require `OPEN`.
No default site or remote startup URL. One session accepts navigation only
to exact scheme/host/effective port; no new windows or automatic external
top-level navigation. To change origin, close this session and start a new
review. JavaScript if explicitly enabled is ordinary webpage JavaScript,
**not** trusted extension code, and cannot access a native/manager bridge
(no IPC, initialization injection, shared management WebView/context/token,
plugin loader, route/controller/privileged APIs or system permission
delegation). WASM reviewed business proposals remain independent; no loader
is added here or in either base APK.

Important boundary: Wry navigation callbacks are not a general subresource
request firewall. CSS/images/fetch/frames and system engine traffic may
contact other origins subject to browser behavior; the user sees that
warning before confirmation. Do not claim full origin-only network,
anonymous browsing, DNS/traffic/proxy isolation, browser sandbox or OS
device-permission coverage merely from navigation callbacks. New browsing
permission/download/window callbacks deny where available. No actual proxy
configuration, no system proxy change, no certificate exception or TLS
weakening. On Windows explicitly replace Wry's default extra arguments
(which disable SmartScreen) with empty args and disable browser extensions/
accelerator keys/context menu in the candidate; on older WebView2 features
may be unsupported. Linux requests ephemeral context; macOS requests
nonpersistent WKWebView store; Windows requests InPrivate and supplies a
fresh private session directory via separate WebContext. No existing
browser/management context is intentionally reused. Real OS privacy
coverage, browser child processes/storage/cleanup and user-data directory
ACL must be tested per platform; no claim of total absence of OS cache,
background traffic or persisted data.

Session retirement closes callback gate, returns from Tao event loop,
drops WebView, window and native context, then tries to delete its own
TempDir. A cleanup or display failure is not reported as verified success.
No background cleanup loop or shared profile. Engine crash, OS kill and
locked files may leave unremoved artifacts; actual device verification
is still required. Native Wry and OS support remain **unverified** on all
targets for this external-origin candidate, especially Android/iOS/
HarmonyOS (not built).

Exact `url=2.5.9` (desktop lock) and `tempfile=3.27.0` (manager lock)
are optional only for this separate crate. No new dependencies in base
packages. Use the included exact independent lock for locked/offline tests:

```sh
cargo generate-lockfile --manifest-path platform/rust-browser-preview/Cargo.toml
cargo test --locked --offline --manifest-path platform/rust-browser-preview/Cargo.toml --features origin-policy
cargo build --locked --offline --manifest-path platform/rust-browser-preview/Cargo.toml --features origin-viewer --bin lxseek-browser-origin
```

Pure tests cover canonical exact localhost origin, same-origin path,
different-port/host/protocol/userinfo rejection, JS choice, explicit
confirmation, closing and dropping sessions/revoking retained callbacks.
Existing inert fixture and tests are unchanged.

### Local-only HTTPS fixture

`tests/https_fixture.py` serves two fixed synthetic loopback TLS origins.
It never reaches public internet or actual user sites. It accepts a
disposable localhost cert/key; e.g. in a writable dedicated test workspace
generate a test-only self-signed certificate with localhost SAN, then run
`--self-test` to prove real Python TLS validation against that explicit
test certificate:

```sh
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost -addext subjectAltName=DNS:localhost -keyout test-key.pem -out test-cert.pem
python3 -B platform/rust-browser-preview/tests/https_fixture.py --cert test-cert.pem --key test-key.pem --self-test
```

For actual native Wry acceptance, the disposable test platform must
already trust this fixture certificate through isolated test setup.
Do not weaken Wry certificate checks, add trust to a real user's system,
or ignore SSL failures. Run fixture without `--self-test`, enter printed
exact local test origin in standalone binary with `--open-origin`, leave
JS disabled, and explicitly confirm. Click same-origin then Home; try
other-origin, HTTP, popup, and download links. Expected: primary root and
next hits; no other/popup hit; no saved download (HTTP download request can
precede deny); TLS errors not bypassed; no management data or bridge;
closing retires all URL gates and confirms owned session directory cleanup.
Inspect local counters after close. Click Script-choice test (expected “Script disabled” with default off;
“Script enabled” only after reopening and explicitly selecting JS). Repeat on the local
synthetic page in a disposable platform only, and test actual resource
behavior separately. Python self-test proves fixture/localhost TLS, not
Wry navigation or profile isolation. No real public endpoint is needed.


## Manual build-only six-target native candidate workflow

`.github/workflows/optional-browser-viewer-check.yaml` is **manual only**,
contents read, main source SHA, no publish/signing/install/GUI traffic.
It requires actual matching GitHub-hosted runner OS/arch, pinned native
Rust 1.100.1, a compiled/actually executed 64-bit host probe, and exact
independent Cargo.lock SHA256
`b061c0b36c6a1f7b1e41795e388450f7ebf2c864bd4648b8d105ec45982bf30b`.
No cross-target or runner substitution. If a native runner is unavailable
or compile fails, report that target as failed/unverified rather than
silently publishing a fallback. Only the Linux optional viewer job installs
GTK/WebKit dev packages; existing Linux headless service/Android graphs and
release workflow are untouched.

Each of Linux/Windows/macOS AMD64/ARM64 runs six origin/inert pure Rust tests
and static bundled-fixture checks. Locked dependencies are fetched before
offline compile; actual target dependency graph must contain exact Wry/Tao/
URL/tempfile pins and no proxy core, WASM interpreter or AIGX/plugin host.
Build both independent native binaries, verify their real ELF/PE32+/Mach-O
header architectures, and package separate versioned candidate zip with
candidate-manifest, independent lock, license/notice, README, archive
SHA256/readback and actual compiler/graph/probe/test receipts. Package
verification is not a signature or process receipt. This workflow does not
open the native viewer, launch a browser, visit any website, modify proxy/
startup/OS trust, install extensions, start a native proxy or exercise
the Wry fixture. No signed candidate/release download is created.

Future native Wry acceptance requires disposable controlled desktop, trusted
temporary localhost cert and observed navigation/cleanup as described above,
plus platform storage/permissions/network coverage. No TLS exceptions.
The resulting native viewer binary archive has a distinct release identity
from existing signed .lxwp guest packages or browser-review proposal
contract; no signature grants guest authority, no automatically loaded
runtime, and no candidate zip enters the base APK updater or desktop
service startup. Before any official optional download, require separate
user authorization, OS signing/notarization where applicable, full
dependency/license distribution review, exact public artifact digest and
actual per-target runtime acceptance. Candidate archives may not be
advertised as finished products.
