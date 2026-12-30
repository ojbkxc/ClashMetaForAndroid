# Rust Geo seed: bounded local decompression candidate

This independent source module and host test harness began at
32ed0470eed9f1113f1980deb10df9b99f11b395. Latest 9ae2a043 still has
byte-identical GeoDatabaseFiles.kt (blob a0f4dbfddcb6bbfbc1e2f7f3fccab26550eee361)
and BundledGeo.kt (blob e3e6e6010c8dde98b16518e59d70cc9a02a16e7d).
It changes no production data, assets, APK, JNI, installer, release or
network behavior. The future Rust APK must reuse its existing Meow FFI,
not ship another native binary.

## Codec already linked by pinned FFI

The pinned Meow FFI e182554db37682b81204f56c4960fec6e677ef6e Cargo.lock
has these exact codec sources/checksums. The host harness uses them:

- zstd 0.14.6: d25f36787002b70aac879a442581115c6e081666bcb8c3ed9e84ce39d7808e7f
- zstd-safe 8.5.0: 0f95732a2aa71ff534f91aeeab9563307c63f6cf74e84c6dac899e6bcdec8fcc
- zstd-sys 2.2.1+zstd.1.6.0: f2942abde77c8e89708627091e1001f664c8f50e4979ca99d0d30a4ee5f40127
- sha2 0.10.9; selected upstream cc, pkg-config, libc, getrandom package
  versions/checksums were also compared and matched the pinned lock.

The only direct dependencies are zstd=0.14.6 (default features off)
and sha2=0.10.9. A future FFI integration must demonstrate that these
are the same package IDs and reuse the already linked dependency
closure, without another codec, .so, CLI or changed unrelated features.
Any required direct dependency declaration and root-lock dependency
list update must retain the existing verified upstream pinning process.
No production wiring or feature/packaging change is made here.

## Actual data measurement vs this offline test

Earlier independent Gradle-lane measurement of the same exact 32ed
Go and Rust APK raw files found byte identity:

| Public asset | Raw bytes | SHA256 |
|---|---:|---|
| geoip.metadb | 8,595,934 | c5204d5f83f1ee351806eb4b717b43d0393c31ff27d41a3feeed8fe22f6283f5 |
| geosite.dat | 4,399,553 | 7c52dd8f1085a863529743896badb8a034b37b28f66f783dd62215b1f5c514e8 |

That lane measured in-memory level-19 compressed sizes 3,579,310 and
865,404 bytes, verified round-trip raw SHA, total 4,444,714 vs actual
ZIP Geo payload 5,565,307. The difference 1,120,593 bytes (~1.07MiB)
is potential codec-only savings, not a measured signed APK size.
Original physical data bytes were unavailable locally to this lane;
tests use synthetic fixtures of the two raw sizes, not the real data.
No re-download or raw/encoded databases were stored here. A later
controlled actual asset experiment must qualify the exact approved
raw bytes, pinned compressor recipe and frame window, resulting
encoded length/hash, ZIP storage, native closure and signed package
bytes. Do not invent a compressed manifest from measured size alone.

## Decoder contract

decode_exact(input, &mut staging_output, SeedSpec) accepts exact
compressed length/SHA256 and exact decoded length/SHA256 from a trusted
packaged manifest, never arbitrary filename or user/runtime manifest.
It streams exactly one ordinary zstd frame with source limited to
specified size + one-byte EOF sentinel, <=32MiB hard input/output cap,
fixed 64KiB buffers, and decoder back-reference window <=2^24 bytes.
This limits the window, not total native RSS. Frame size is never used
to allocate the result. Require actual two asset frames to fit.

Reject bad magic, oversized-window, truncated/corrupt or skippable
frame, concatenation/trailing bytes and wrong length/SHA. zstd 0.14.6
finish() ignores epilogue errors; explicitly use checked finish_frame(),
into_inner(), buffered EOF, both actual hashes and exact lengths.
A failed input/output, injected ENOSPC or flush error cannot produce
a success receipt. Errors are fixed codes, without raw bytes or path.
Failure can occur even after all decoded bytes were emitted: the
caller must discard the private staging sink unless the final receipt
is valid.

## Reuse the existing installer

GeoDatabaseFiles.kt already owns JVM and cross-process lock, actual
first alias selection, existing nonempty seed/custom-file preservation,
same-directory .geo-install.pending staging, file sync, rename and
failure cleanup. Never replace this with a second installer. Future
Rust-seed adapter changes only the source-to-temporary-sink writer,
not target paths, locking, manual raw imports or existing user data.
Use the same FFI decoder on a trusted packaged compressed asset; if
passing FDs define exact offset/range and borrow/dup/close ownership
(AssetFileDescriptor need not span a whole APK file). With InputStream,
late decoder error must throw IOException before EOF, not be lost
after supplying all bytes; direct native staging writes must return
verified final length/hash receipt before sync+rename. Keep manual
imports raw and do not read assets or overwrite a nonempty database.
Failed/partial decode preserves previous data, never installs a half
database. No new signature bypass, network fallback or data download.

## Actual local verification

Pinned Rust 1.100.1 Linux Debug 7/7 and Release 7/7, zero ignored or
filtered; strict Clippy, format, locked release example build. Synthetic
level19 exact codec encode/decode at both measured raw sizes repeated,
checked both SHA/length; corrupt/truncated epilogue and checksum,
trailing/concatenated/skippable inputs, exact window cap using actual
encoder, wrong spec/hash/length, one-byte chunks, source read failure
even after final compressed byte, injected writer ENOSPC/flush failure.
No disk exhaustion or Android timing/RSS was measured.

Actual unchanged Kotlin GeoDatabaseFiles, its five original tests
plus three integration tests compiled with Kotlin 2.1/JVM21.
JUnit 8/8 passes. New integration fixture invokes exact release Rust
decoder test subprocess and streams verified data into the existing
installer, checks repeated startup, exact raw output and alias, user
file retention, corruption and late SHA failure cleanup/atomic rollback,
and retry. The fixture example is strictly local test code, never
packaged in Android or shipped as a second installer.

Host test commands (with locked codec crates in local cache):
    cargo fmt --all -- --check
    cargo clippy --locked --offline --all-targets -- -D warnings
    cargo test --locked --offline
    cargo test --locked --offline --release
    cargo build --locked --offline --release --example fixture_stream

Compile actual GeoDatabaseFiles.kt, GeoDatabaseFilesTest.kt and
tests/fixtures/GeoCodecInstallerFixtureTest.kt with Kotlin stdlib/JUnit4,
and set -Dgeo.codec.fixture to the locally built example. The fixture
checks actual subprocess completion before EOF. Tests operate only
in private synthetic temp paths. Actual Android bridge, approved raw
compressed manifest/asset window, APK size, cold-start overhead,
memory and device/power-loss behavior remain untested. Compression
adds one-off first-seed CPU/IO and native context overhead; existing
nonempty databases remain untouched. No default activation or push.
