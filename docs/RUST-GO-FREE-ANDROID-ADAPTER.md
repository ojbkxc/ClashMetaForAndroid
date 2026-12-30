# Android Meow without Go: migration boundary

The optional build uses `-PcmfaEngine=rust -PcmfaRustNoGo=true`.
The Android UI, download client and installation transaction stay in Kotlin.
The profile parser, compiler and tunnel run in Rust. See the
[packaging checks and device requirements](PURE-RUST-PARITY.md).

## Original Go and hybrid inventory

The reference revision is `32ed0470eed9f1113f1980deb10df9b99f11b395`.
The only direct production references to the Go JNI `Bridge` are
`core/Clash.kt`, `core/RustProfile.kt`,
`core/rust/RustNodeShares.kt`, and
`service/route/LocalPurposeRoutes.kt` (relative to the Java package
roots). `Bridge.kt` itself loads `libbridge.so`, which calls libclash;
its Rust branch initializes import-only Go, not a Go traffic engine.
`MeowCore.kt` loads `libmeow_android_ffi.so` separately.

| Rust Android entry | Old reachable Go helper | Required owner / parity |
|---|---|---|
| Account V2Board sync, add subscription, file and QR import, refresh | `ProfileProcessor.validate → Clash.fetchAndValid → Bridge.nativeFetchAndValid` | Rust format conversion/validation; authorized HTTPS downloader/HTTP metadata, cancellation, prior valid profile staging/recovery, existing DB/FS commit. Account auth, issuer binding and panel WebView/native login stay existing Kotlin; no credential destination migration. |
| Offline/staged profile validation, actual startup | `RustProfile.read → nativeRustProfileCheck` | Rust strict supported-profile compiler. Exact source and prepared fingerprints, options, auth, rules/group order, DNS/TUN bounds; actual Meow native validation before commit/start. Do not expose prepared credentials in IPC/log. |
| Mode preference and main/proxy mode toggle | `nativeReadOverride`, `nativeWriteOverride`, `nativeClearOverride` | **This candidate migrates these three calls** in Rust only to the local Kotlin store below. Existing Meow authenticated mode patch/readback stays real. |
| Home globe's verified actual region-name directory even while disconnected | `ProfileManager.queryHomeRegions → Clash.queryHomeRegionNames → nativeQueryHomeRegionNames` | Rust parser of the exact installed file and eligible local provider cache with bounded leaf-only receipt. Reuse shared Kotlin region classifier; no fabricated countries or provider downloads merely for UI. |
| User-confirmed local single node link/QR | `RustNodeShareRuntime.shares → nativeQueryRustNodeShare/nativeExportRustNodeShare` | Rust static leaf export of exact eligible source and runtime digest/group membership, current controller generation and once-only 60-second ticket. Go-free encoder must actually round-trip HY2/AnyTLS; VLESS xudp still gated unless equivalent. Keep URL/account/provider profiles excluded. |
| Rust local website/application policy candidate (not enabled) | `LocalPurposeRoutes.load → nativePrepareRustLocalPolicyBytes` | The existing production gate remains false; implement a Rust policy compiler/readback only if exact authored order, identity guard, stale/unsupported rows and rollback are verified. This is not a live Rust capability. |

Remaining Go Bridge declarations are Go-only at their call sites today:
`nativeReset`, `nativeForceGc`, `nativeSuspend`,
`nativeQueryTunnelState`, `nativeQueryTrafficNow/Total`,
`nativeActiveTrafficSnapshot`, `nativeReadGoActiveConnectionSnapshot`,
`nativeNotifyDnsChanged`, `nativeSetNodeProbeNetwork`,
`nativeClearNodeProbeNetwork`, `nativeNotifyNetworkChanged`,
`nativeNotifyTimeZoneChanged`, `nativeNotifyInstalledAppChanged`,
`nativeStartTun/StopTun`, `nativeStartHttp/StopHttp`,
`nativeQueryGroupNames`, `nativeQueryGroup`,
`nativeQueryProxyGroupSelections`, `nativeQuerySelectedHomeProxy`,
`nativeHealthCheck`, `nativeRetestNode`, `nativeHealthCheckAll`,
`nativePatchSelector`, `nativeLoad`, `nativeLoadPurposeRoutes`,
`nativeQueryPurposeRoutes`, `nativeQueryNodeShare`,
`nativeExportNodeShare`, `nativeQueryProviders`, `nativeUpdateProvider`,
`nativeQueryConfiguration`, `nativeClearNetworkDiagnostics`,
`nativeSubscribeLogcat`, and `nativeInit` (Go initialization).
The native CoreVersion declaration is not referenced by the Kotlin flow.
The node probe owner is never installed in Rust, so subsequent probe
updates cannot use Go. Rust uses actual Meow control, traffic snapshot,
network events, DNS and TUN for the supported equivalents; direct entrance
retest, Go-specific configuration, log capture, and diagnostics cleanup
remain explicitly unsupported by this preview. Those functions cannot be
claimed as parity purely because the Kotlin UI compiles.

## Pure Android integration

The Gradle source set excludes the original `Bridge.kt` in this variant.
`PureBridge.kt` provides the active profile methods and fails closed on
Go-only dispatch. `PureTransfer.kt` keeps a cancellable call per request
and bounds decoded bytes before invoking the profile adapter. The original
service owns the staging lock, validation, account checks and install.
The Android ABI check scans the base and splits for one ARM64 Meow library.

The pure update channel requires the `android-rust-pure-version-code` marker,
`cmfa-v<version>-rust-pure-alpha-arm64-v8a.apk` and its checksum. The signed
manifest must identify engine `rust` and packaging `rust-pure`. Package,
version, signing identity and native inventory checks also apply.

## Mode preference: implemented independent Android migration

The persistent private path remains `filesDir/clash/override.json`.
A valid existing mode-only object is read unchanged without migration;
unknown Go fields may be displayed as previously but never rewritten,
applied or deleted under a guessed reduced Rust interpretation.
The mode-only parser accepts no direct/script modes, null, extraneous
fields, duplicate keys, malformed objects or excessive documents.
Only Rule/Global or the absent mode is accepted. Persistent data is
bounded/strict UTF-8, reads are closed, temporary files are local to the
same parent, flushed and atomically renamed with Android API 21 `Os.rename`
(the local JVM tests use same-directory host rename), and a successful write
requires exact readback. Failure before rename retains old bytes. A failed/uncertain
postcondition is not success. Session override remains process-local,
reset at service startup/shutdown; its accepted mode shadows persisted
mode. Do not broaden it into a separate persistent runtime configuration.

A live session mode write calls the existing synchronized
`RustEngineRuntime.setModeIfRunning → RustControl.setMode` which makes
the authenticated Meow PATCH and verifies actual mode readback. The new
session preference is recorded only after this callback returns success.
No runtime effect is simulated. Unknown/incompatible existing persistent
data cannot be bypassed just because a session mode is selected.
Go's old JNI preference path is unchanged. This local Kotlin preference
operation is deliberately in the Android adapter, not in Meow transport.

## Validation

- Local Kotlin SDK35/JVM21 tests exercise existing mode JSON, process-local
  session precedence, actual same-directory rename and readback, old
  incompatible/corrupt bytes, symlink rejection, failed atomic replacement,
  and no accepted session update on a failed live acknowledgement.
- `core/src/rust/test_profile_jni.py` exercises the JNI byte interface in a
  desktop JVM with generated data and checks stale-row rejection.
- The separate Android build verifies the release DEX and native library.
  Device tests must still establish VPN ownership, authenticated runtime
  readback, local routing, real network changes and in-place upgrades.
