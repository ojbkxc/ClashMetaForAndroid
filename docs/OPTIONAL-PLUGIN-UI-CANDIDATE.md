# Optional extensions · presentation candidate (76c6986)

Scope: private UI model and interaction contract, not a shipped plugin manager.
No current Android activity, Web navigation, host runtime, configuration store,
installer, catalog, signing, download, permissions, API endpoint or IPC changes.

## One discovery entry, no default friction

- Existing Android Go/Mihomo remains untouched. New Rust APK without a verified
  optional extension capability does not show the entry at all, does not prompt
  for download/permissions, and continues normal subscriptions, routing and
  VPN startup without a plugin. A reviewed data-pack consumer may be supported
  separately from an executable host; no WASM runtime is added to the base APK.
- Android: one "可选扩展" row in Settings (not a duplicate home/advanced menu).
  Use SettingsActivity, SettingsDesign and design_settings.xml with the existing
  readable-width and accessibility-heading conventions. Add an owned
  PluginCenterActivity / PluginCenterDesign only after a real verified
  manager adapter exists. It receives a typed, bounded immutable projection;
  never give Activity direct access to plugin storage, package paths, downloader
  or signer. Existing BaseActivity lifecycle and request-channel handling
  stop/retire the view on hidden/paused/destroyed or manager replacement.
- Shared WebUI: new read capability, supplied by a future authenticated
  adapter, may add one "可选扩展" tool/settings destination through
  availablePages and ui.mjs. Current production main.mjs is OFFLINE,
  connect-src 'none'; this candidate is not imported, not in the deployable
  file allowlist, and has no HTTP/WebSocket, localStorage, postMessage, host
  transport, writes or fixture injection into the existing model.
- Linux headless browser and desktop shell share the same components,
  vocabulary, permission descriptions and intent shapes. Narrow viewport
  uses one column/details sheet; wide viewport uses the same list+detail
  component, not separate device pages. Existing 48dp hit targets, neutral
  light/dark palette, 16–20dp page margin/card radius, 320/360/393/412 width,
  >900px sidebar, font scale 1/1.3/1.5, keyboard focus and reduced motion.
  Avoid raw plugin-provided HTML, logos, CSS, scripts and links; use approved
  host-authored labels or validated ASCII ID+canonical version with a generic
  local icon.

## Page and operations

| Area | Truthful presentation |
|---|---|
| List | tabs "已安装 / 可发现", optional filtered search; exact reviewed ID, type 数据扩展 / 执行扩展, installed and available version, capability-specific state. An explicitly verified empty list is different from unknown/unsupported. No account, mandatory onboarding, promo, realtime polling or background scan. |
| Details | signed catalog ID, signer/key review identity, package digest fingerprint, version, exact approved download size, compatibility result from host, finite capabilities; distinguish actual installed metadata from catalog candidate. Show permission purpose/added/retained/removed, not raw guest descriptions. |
| Install | user chooses reviewed candidate → native exact plan includes current scope/revision, old/new manifest/package SHA, signer, declared permissions, storage/size → explicit approval by host native confirmation → bounded signed stage → actual installed inactive receipt/readback. Download completion does not imply installation. Cancel doesn't clear old config and does not retry. |
| Update | review old/new exact versions/pack hashes, added/removed caps, any new signer/channel; only an independently authorized compatible update. Existing active plugin must stop first with actual readback. Update ends inactive, retaining old verified package for rollback under manager policy; no auto enable or hidden authorization inheritance. |
| Enable | explicit user gesture and separate permission review, only reviewed hosted kind/actual compatible host and recorded inactive state. Activation/health state read from actual consumer or runtime; only matching verified live activation can display "已启用". Successful invocation is separately measured. |
| Disable | keep installed package, stop/revoke plugin capability, actual inactive/disabled readback; never stop or change the core VPN just to disable an extension. |
| Uninstall | only after verified inactive, show exact reviewed package and effect. Remove plugin only, not base VPN/storage/subscriptions or already confirmed saved rules. Clear optional plugin data is a separate explicit future action. |
| Failure | downloading/validating/awaiting confirmation/member incompatible/failed/needs recovery are distinct. Unknown transport after submit → "结果未确认，重新打开查看"; no blind replay, no optimistic row/state change or retry. Exact failed receipt and authoritative updated rows may show failure. NeedsRecovery is read-only until actual reviewed recovery, not a retry button. |
| No host | no execute menu or install button; no dynamic code fallback. Existing native/portable control UI stays as-is. Base normal routing works offline. |

The model accepts a PRIVATE normalized host-reviewed projection, not a
signed catalog manifest or public wire schema. Lane 2 owns signed manifest and
capability IDs; lane 3 owns installed/disabled/removed revision+digest and
recovery transactions; runtime owns verified active/failed state. A future
host adapter must verify trusted authority and map those exact receipts to
this presentation, canonicalize rows and reject stale/foreign scope. It may
expose only actual offered actions, not infer support by CPU/OS or plugin kind.

## Model contract and integration prerequisites

plugin-model.mjs is an isolated projection/session reducer:
strict schema/version, ≤128 presented rows, bounded IDs, finite capability
labels and actions, SHA256 and canonical decimal revisions/version/byte size,
one outstanding proposal, 256 single-use request IDs with no unsafe eviction,
immutable records, owner/session/revision high water, foreign/offline closes
the view. Candidate size ceiling 128MiB is a presentation bound, not permis-
sion to download; actual installer/host limits are authoritative and may be
lower. Any malformed projection is hidden. Exact old/new refs and permission
diff are captured for review; a new snapshot invalidates stale review.
Confirm only creates a scoped description; never invokes or authorizes a
native operation. "Confirmed" requires matching native outcome and newer
authoritative readback with action-specific actual package/activation state,
not just a successful install receipt. Unknown result closes the session; a
new authenticated real owner must resolve the latest state without replay.

Current recognized manifest capabilities from lane 2: rank_hint,
read_reviewed_status, propose_set_mode, propose_select_target,
request_configured_aigx. UI descriptions explain recommendations or typed
drafts, not direct execution or arbitrary network access. Only rank_hint is
planned for first isolated runtime fixture. Data packs have no executable
capability; activation requires verified typed data consumer. AIGX
request_configured_aigx is a future preapproved gateway request, not broad
network access or secret disclosure. Unknown capability or undeclared action
does not become permission. No guest-generated label except validated
ID/version in the candidate.

The exact UI adapter and real runtime must additionally prove per-candidate
compatibility, signature/trust/channel, catalog manifest identity, manager
and runtime generations, explicit native confirmation receipt bound to the
current owner/revision/target, cancellation, write authority, local private
storage/quotas, revocation and clear cleanup. This pure presentation check
is not cryptographic provenance or an authorization layer. It is intentionally
not wired to a production transport, navigation or installer; Android
native DTO mapping must preserve the same semantics and use actual typed
adapter rather than embed an extra JS engine solely for UI.

## Mobile distribution

Android APK: official Google Play Device and Network Abuse policy prohibits
downloading executable dex/JAR/.so outside Play; interpreter exception still
requires policy-compliant behavior and does not grant unrestricted app APIs.
Android security guidance advises avoiding remote dynamic code loading.
Therefore no downloaded in-process APK libraries/DEX, package-manager
permission tricks, root/Shizuku transfer, silent sideload, arbitrary WASI or
credential/file/network authority. Approved data-pack download can be
independent. Execute WASM only on a separately validated installation channel,
host/runtime and policy review; if using Play-distributed host, distribute
its native executable updates through Play. Do not present unavailable
capability as "download host" until such channel is established. Android
direct-download app still needs platform signing, sandbox/privacy, consent,
independent host identity and actual acceptance. iOS App Review §2.5.2
restricts externally introduced executable functionality; §4.7 is not blanket
permission. Start with signed static data and reviewed bundled functionality
until exact channel/feature review approves a host; macOS notarization/App
Store restrictions apply separately. HarmonyOS NEXT needs actual official
channel/toolchain review before exposing execution. Linux/Windows/macOS
desktop external host still requires verified signature, permissions,
compatible platform and safe lifecycle.

Official references (review channel-specific current rules before shipping):
- https://developer.android.com/privacy-and-security/risks/dynamic-code-loading
- https://support.google.com/googleplay/android-developer/answer/16559646
- https://developer.apple.com/app-store/review/guidelines/

## Test

node --test platform/web-ui/tests/plugin-model.test.mjs

Synthetic test-only: hidden and read-only; malformed/duplicate/overlimit;
bounded capabilities and data vs execution; distinct installed/disabled/
unverified/failed/recovery; exact app-independent action readback; permission
diff, stale consent, foreign session, same revision equivocation, unknown
outcome and one-shot request bounds. No real plugin install, UI rendering,
Android instrumentation, host/network execution or production capability
identified by this test. Future gate checks default APK/Web payload excludes
optional runtime and plugin entry, verified host reachability, no downgrade,
40px/48dp touch layout and mobile/desktop screen-reader/keyboard acceptance.
