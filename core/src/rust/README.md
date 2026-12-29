# Meow ARM64 JNI source and build

This directory maintains the pinned native input for the Rust variant only. The standard Mihomo build does not fetch it. No precompiled engine or fake substitute is checked in.

| Input | Pinned version |
|---|---|
| [meow-android FFI adapter](https://github.com/meow-rs/meow-android/tree/e182554db37682b81204f56c4960fec6e677ef6e/core/src/main/rust/meow-android-ffi) | e182554db37682b81204f56c4960fec6e677ef6e |
| [meow-rs](https://github.com/meow-rs/meow-rs/tree/5ace53975cb654b8d26b7359bbe7390cb2c7ef61) | v0.34.1, 5ace53975cb654b8d26b7359bbe7390cb2c7ef61, **as resolved in the adapter lock** |
| Rust | 1.100.1 (engine toolchain pin), target aarch64-linux-android |
| Android | API 21, arm64-v8a, project NDK 29.0.14206865 |

Install the pinned toolchain and Rust target, Python 3.9+, Git, CMake 3.x, a host C/C++ compiler, libclang for bindgen, make, ninja, Perl, and pkg-config on Linux x86_64 or macOS. Set ANDROID_NDK_HOME; CMAKE can point to the Android SDK's CMake 3.x. Build from repo root:

```sh
python3 tools/build_meow_ffi.py --output build/meow-jni/arm64-v8a/libmeow_android_ffi.so
```

For read-only local sources, add `--source /path/to/meow-android`. Cargo still needs its pinned engine/compiler/dependency cache. After priming all dependencies, use `--offline` to deny Cargo and wrapper downloads. No application account, subscription, or signing credentials are required for this build. The dependency graph and source are pinned, not a claim of cross-host bit-for-bit binary identity. Never publish an APK solely on the basis of these host checks.

```sh
python3 tools/prepare_meow_ffi.py --source ../meow-android --offline --dest /tmp/new-meow-ffi-crate
MEOW_ANDROID_SOURCE=../meow-android python3 -B core/src/rust/test_build.py -v
```

Preparation uses immutable Git objects, verifies the FFI tree and Cargo.lock, and applies the application-specific, checksum-checked diffs. The controller binds its loopback listener before reporting startup success and requires an app-generated credential. The diagnostics diff prevents subscriptions from enabling logbook/traffic-ledger persistence and avoids raw Android logcat output. Native start fails closed on a missing selected profile. TUN tasks own a duplicated fd until their last reader/writer has actually exited. Start returns success only after epoll registration and lwIP initialization; an absent receipt or initialization error triggers bounded shutdown. Both native validation and startup fail on an invalid profile resolver instead of silently replacing it with the built-in resolver. Go is unchanged.

Native build follows the upstream compiler/linker setup for BoringSSL, bindgen, lwIP, and static libc++; Cargo runs with `--locked`. Before copying the result, the build checks the ELF machine/type, 16 KiB LOAD segments, Android system library dependencies, and the complete 29-symbol JNI interface of `io.github.madeye.meow.core.MeowCore`. The wrapper and core MIT notices are included beside this document; retain them in redistributed artifacts, and audit transitive license notices for release.

**Updating:** move the adapter pin together with its tree hash and Cargo.lock hash; read the engine commit from the lockfile, not its main branch. Check for ABI/Java callback changes against `jni.exports` and the app bridge. Rebase the small local diffs; check patched-source digests and both MIT notices; update the toolchain pin from the locked engine. Build and test the APKs independently, including controller startup, Android socket protection, traffic, stop, and restart on an actual device.

**App-owner candidate:** the pinned FFI now includes a separate, unused guarded TUN attach JNI entry. It checks exact compiler-issued app bindings and supported rule ordering, performs fresh owner verification for bound UIDs without falling back to cached package names, and fails guarded attach if the Android owner callback cannot be used. This does not enable app-purpose routes in the Rust preview: complete authenticated rule/target/mode/session readback, service installation and lifecycle/instrumentation verification remain required.
