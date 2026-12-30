# Optional WASM runtime build and distribution acceptance

This is a separate, opt-in workstream. The Android v2.0.3 stable Go APK and
manual pure Rust APK remain unchanged, as do their application ID, build
code, updater, signatures and supported native protocols. Do not move
existing protocol, profile, DNS, Geo, routing, login or traffic features
into a download-only plugin. Missing/disabled plugins must not prevent
ordinary offline startup or connection.

## Current measured base and scope

The exact existing 76c69863 ARM64 unsigned QA artifacts were read locally,
not rebuilt or downloaded a second time:

| Engine | APK bytes | Existing native ZIP payload | Extracted native bytes | Executable plugin data members |
| --- | ---: | ---: | ---: | ---: |
| Go | 26,053,692 | 15,481,529 | 45,546,592 | 0 |
| Pure Rust | 25,862,814 | 15,263,770 | 34,319,520 | 0 |

APK SHA-256s are Go
`8f84b99d821fec31dcb453b534f7dcf42de585602c4890ebba46bff52e2ce0c7`
and pure Rust
`b0fea4653082961b65ced551872b8ada9027378346d7d0bc91be6a0cdfc704f0`.
The new inventory check accepted exactly the original Go
`libclash.so + libbridge.so` and the pure Rust
`libmeow_android_ffi.so`, with no executable plugin data. This inventory
check alone cannot rule out interpreter code statically linked into an
existing shared object. The old Go lock already lists an indirect wazero
dependency; a compiled active graph must establish whether that legacy
dependency is linked. No legacy Go code or feature may be removed to make
the new optional Rust host smaller. Go only needs the no-new-plugin
inventory gate; the new pure Rust base additionally requires a **target
resolved** Cargo dependency gate.

The staged Android base graph is produced from the same pinned Meow FFI
preparation and pure-profile attachment used by the APK compiler, with
`cargo tree --locked --offline --target aarch64-linux-android --edges normal,build`.
Do not scan all lockfile package names as though they were selected Android
code (target-specific WASI bindings may be in the lock and not active).
The previously measured e278930 Android base A/B graph had 382 resolved
package identities and the exact pure lock
`c41bd0f241ec3bce48bfc7a893f44deacf72b6244ca467ced207f6cf5955f718`.
A fresh 76c local graph attempt was blocked by an uncached pinned offline
lwip git dependency; the dedicated future CI bootstrap fetches the exact
locked sources before the offline graph check. No graph is fabricated.

## Native host candidate and CI

Runtime crate `platform/rust-plugin-runtime` (package
`lxseek-rust-plugin-runtime`) is separate from
`platform/rust-plugin-contract` and `platform/rust-plugin-package`.
The shared contract/package can be reviewed independently; nothing in
Android, Meow FFI, Go, or ordinary service startup depends on the
interpreter. Production runtime dependencies use exact Wasmi 2.0.6, source
tag v2.0.6 commit `73043945031ca07ab283bcad9d0d45c0c01cb4c7`, stable
validation, std, extra safety checks and portable dispatch, default
features disabled. Wasmi source: https://github.com/wasmi-labs/wasmi/tree/v2.0.6 .
No WAT, WASI, JIT, alternative engine, memory64 or default feature closure in
the runtime production graph; WAT only in test/dev graph. Preserve
validation, bounded memory/fuel/control contracts. The production graph
gate rejects another interpreter/service and unexpected Wasmi pins/features.
The graph is dependency evidence, not proof of an OS sandbox or guest
behavior.

Manual `.github/workflows/rust-plugin-isolation-check.yaml` first resolves
the Android base graph; then runs six independent 64-bit native host
contract/library checks (Linux amd64/arm64, Windows amd64/arm64, macOS
amd64/arm64). The same labels and pinned Rust 1.100.1 are already used by
the shared portable contract work. Verify hosted runner architecture,
matching native compiler and actually execute a tiny native OS/arch/64-bit
probe. Fetch all reviewed lockfiles initially; thereafter locked offline
fmt/Clippy, Debug and Release tests plus release library build.
Every matrix cell records actual lock hashes, compiler/target, active
production feature rows, logs and measured rlib SHA/size. Do not silently
substitute x86, emulator, host target or skip a failed runner. A native
library test or rlib is **not** a worker executable, installer, sandbox,
or installable product. CI uploads receipts, not libraries for users.
The worker-header gate only detects matching 64-bit ELF, PE32+, Mach-O
headers; actual process sandbox and signed installer tests remain required.
The workflow has read-only repository permissions, no signer secrets,
no GitHub Release operations, and is manual only.

The first local Linux amd64 build with Rust 1.100.1 and locked dependencies
passed Debug and Release suites for contract (11/11 each), package (15/15
each), and runtime (8/8 each), with fmt and Clippy also passing. The package
store was exercised on Linux only; the runtime library does not yet provide
an authorized, isolated executable host on any system.

For an upcoming Android release, wire the following
small verification calls into the existing final unsigned APK gates
(without any profile/Gradle dependency changes). Their source path should
also be in the pure-build workflow filter:
```sh
python3 -B tools/verify_plugin_isolation.py apk --engine go "$go_apk"
python3 -B tools/verify_plugin_isolation.py apk --engine rust "$rust_apk"
```
For a future actual same-source metadata A/B (identical native binaries and Geo data), use:

```sh
python3 -B tools/verify_plugin_isolation.py apk-budget --engine rust \
  --commit <exact-source-sha> --baseline <base-control.apk> --candidate <base-with-catalog.apk>
```

This checks actual APK file size against 128 KiB target, source metadata, exact
native and Geo member contents, and no executable plugin data. Run existing
full package gates and active graph verification separately. A real
same-source catalogue A/B has not yet been built.

Run the dedicated Android resolved graph gate on the same committed
source as each new pure release. Existing signing/ABI/R8 gates remain
unchanged; APK inventory receipt is an additional, not substitute, gate.

## Measured budget and when a host may become distributable

Budgets are acceptance targets, **not** unmeasured claims:
- Base Android APK: zero additional WASM runtime dependencies/libraries and
  executable plugin payloads, no extra resident process, VPN permission or
  background work. Optional catalogue/IPC metadata target <=128 KiB
  compressed delta on a same-source paired build. Compare actual APK
  archive members, extracted bytes, production dependency graph/lock and
  signed bytes; report baseline+host+all installed plugin files as well as
  base-only size. Do not count moving bytes elsewhere as savings.
- Optional worker: real release executable/package measured separately per
  exact native target. Target <=1 MiB compressed incremental runtime or
  <=2 MiB compressed whole independent host package, not a promised
  measurement. Current rlib-only build is a library-size diagnostic, not
  these budgets. Compare same features, same source/compiler, release
  opt-level 3 vs s one variable at a time only after actual executable.
- With same-device no-plugin baseline, verify zero new wake/process,
  CPU/PSS/first-start and traffic-path p95/throughput within a predefined
  2–5% measurement-noise threshold. At least 20 alternating repetitions;
  synthetic local inputs only, no user traffic or external servers.
  Optional execution is off the packet/DNS/TUN hot path. Actual worker
  invocation needs parent-enforced hard deadlines/kill, limits on memory,
  stack, output and frame, and no inherited FS/network/account capability.
  Benchmark warm/cold wall p50/p95, CPU, peak RSS and Android PSS, with
  20/500/4096 synthetic data, bounded/failure/reload/version/rollback tests.

Only after actual worker and OS sandbox acceptance create independent
candidate worker artifacts, not a second copy inside base APK. Proposed
names (future, not yet published):
- `BluePlanet-WASM-Host-v<hostVersion>-linux-amd64.tar.zst` and `-linux-arm64.tar.zst`
- `BluePlanet-WASM-Host-v<hostVersion>-windows-amd64.zip` and `-windows-arm64.zip`
- `BluePlanet-WASM-Host-v<hostVersion>-macos-amd64.zip` and `-macos-arm64.zip`
- Separately installed Android companion
  `BluePlanet-WASM-Host-v<hostVersion>-android-arm64-v8a.apk` only once
  its distinct package, signature-verified limited Binder service and
  Android-native device tests exist. Never download a new .so/Dex into the
  Android main package. No VPN/root privilege or network permission for
  guest. No claim of Android host support from an ARM64 Linux host build.
- Versioned architecture-neutral signed `<plugin-id>-v<pluginVersion>-abi<ABI>.lxwp`
  data package containing the exact manifest, content digest and verified
  payload of the bounded module-package contract; a wasm32 guest binary is
  an architecture-neutral VM format, not 32-bit native application support.
  A test fixture signature is not a release signature.

Keep exact per-platform source SHA, ABI, lock/feature graph, native ELF/PE/MachO,
binary/ZIP hash, authenticated package and actual test receipts. Native OS
signing/notarization are separate real gates. No universal/fat or x86/ARMv7
native artifacts. Linux/NAS/Docker require their own non-root process and
platform package checks; OpenWrt needs explicit musl/64-bit device tests,
not a renamed Linux GNU artifact. iOS/iPadOS/HarmonyOS NEXT remain
unimplemented and need their platform-native review and code-loading
constraints respected.

Host/plugin update/rollback are independent of Android v2.0.3 and off by
default. Verify publisher trust, ABI/schema, version, declared capabilities,
payload digest/signature and actual loaded receipt before atomic promotion.
Retain last verified package and configuration on install/start/sandbox
failure; explicit current-version activation must not reactivate revoked or
tampered plugins. A compatibility rollback is approved to a previously
trusted version; do not disable a trust-store revocation/anti-rollback
policy. Never automatically install/enable remote executable plugins. No
new network adapter, native protocol, or packet-level plugin capability
in this candidate. Public signing/upload is a separately authorized future
operation; keep Android's canonical Go/raw pure preview assets and updater
markers untouched.
