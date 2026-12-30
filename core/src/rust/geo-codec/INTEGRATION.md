# Opt-in static Geo integration candidate (9ae2a043)

Base 9ae2a043cf3b1840ee1f2e59d3298e3b4a0c70e4. This adds the optional
file decoder module and Android source adapter to the same reviewed pure
Rust FFI. No existing network, protocol, Go, account or profile behavior
is modified. No live Android APK/device build measured by this lane.

## Coordinated build/asset contract

The companion Gradle patch must define GEO_SEED_EXPERIMENT in generated
BuildConfig (default false) from cmfaGeoSeedExperiment=true, only allowed
in pure Rust. Both raw and compressed experimental A/B cells use TRUE,
same generated DEX and native code. cmfaGeoExperimentMode=raw|zstd must be
asset-only, not feature flag or native input. Default false keeps existing
MeowCore declaration unchanged and common RustGeoSeedDecoder unsupported
stub; experimental pure generated source substitutes the actual adapter in
core/src/geoSeedExperiment/java and includes ONLY the opt-in extra native
declaration. Both cells call tools/build_meow_ffi.py --pure-profile
--geo-seed-experiment. The script uses separate native target cache,
requires real experimental exported symbol (and rejects it in defaults),
then attaches after original upstream+pure lock verification. The only
lock additions are local package lxseek-geo-codec and root dependency
reference; exact zstd0.14.6, zstd-safe8.5.0, zstd-sys2.2.1+zstd.1.6.0,
sha2 and existing graph otherwise unchanged. Geo attached lock SHA256:
acc7f03fb8ecd3e1f50b03f74e50931fb45995ffffca853d915bd40819b596f4.
No duplicate APK library or host fixture executable is packaged.

Experimental declaration in MeowCore:
    external fun nativeDecodeGeoSeed(inputFd: Int, outputFd: Int,
        offset: Long, encodedBytes: Long, encodedSha: String,
        rawBytes: Long, rawSha: String): Int
JVM descriptor (IIJJLjava/lang/String;JLjava/lang/String;)I, actual
symbol Java_io_github_madeye_meow_core_MeowCore_nativeDecodeGeoSeed.

Raw experiment has only normal raw assets, no experimental directory.
Compressed experiment has only exact 3 files:
    assets/geo-seed-experiment/manifest.json
    assets/geo-seed-experiment/geoip.metadb.zst
    assets/geo-seed-experiment/geosite.dat.zst
Manifest canonical sorted compact ASCII JSON (optional one final LF):
    {"codec":"zstd","files":{"geoip.metadb":{"encoded_bytes":N,"encoded_sha256":"hex","raw_bytes":N,"raw_sha256":"hex"},"geosite.dat":{...}},"schema_version":1}
Lengths actual positive bounded decimals (encoded >=4, raw >=1, both
<=32MiB); lowercase exact SHA64 nonzero. A later signed build comparator
must verify manifests/asset bytes against actual approved original Geo
data, actual decode, .zst ZIP STORED (AssetManager.openFd requires exact
span) and same non-Geo payload between raw and compressed A/B APKs.
No guessed hashes, synthetic assets or second raw copies in product.

## Failure and ownership boundary

Existing GeoDatabaseFiles remains sole JVM+cross-process install lock,
actual alias selection, private .geo-install.pending, fd.sync and atomic
rename. Existing raw imports remain raw. Shared writer callback handles
only missing/empty seeds. Nonempty local/custom files skip ALL asset
reads. Even experimental inventory/manifest parsing lazy inside that
missing-seed callback. Empty experiment directory selects raw A/B baseline;
any nonempty directory must have exactly three known files. Missing/extra
asset, duplicate/oversized/noncanonical manifest or archive/decode error
throws IOException without fallback, sync/rename or active file overwrite.
One seed may successfully install before another fails, consistent with
existing per-file installer semantics.

Only opt-in actual Kotlin adapter opens stored asset descriptor, validates
declared range, borrows original and duplicates pending output descriptor.
Native creates independent F_DUPFD_CLOEXEC copies, reads only exact offset
and length through pread on regular source (does not touch original
position), requires separate empty regular pending output at position0,
bounds input/output and verifies exact both SHA/length plus full zstd
frame epilogue. All handles retained by caller remain caller-owned.
Native success only after exact decoded byte count, output position and
file size. Actual installer sync/rename after that receipt; no native
rename, path selection, live file writes, network fallback or OS action.
Any partial output or late integrity failure is discarded by existing
finally cleanup. JNI fixed status, no raw error text or source data.

## Actual local gates

- Previous exact zstd0.14.6 codec Debug7/7 + Release7/7, strict lint,
  format and window/size/hash/ENOSPC synthetic checks. Previous host
  Kotlin integration3 + original5 against same native codec, preserved.
- New actual 9ae2a043 host JNI fixture (prepared immutable FFI + pure +
  Geo attachment, same exact lock package/checksums, host-minimal crate
  ONLY for test, real local JNI with -Xcheck:jni): verifies real source
  span surrounded by unrelated bytes, descriptor position/ownership,
  bad/negative FDs, offset, short or oversized span, trailing data,
  late wrong raw digest and nonempty previous file refusal. PASS.
- Kotlin2.1 JVM21 actual source installer original5 + manifest/writer5
  + native codec stream installer3 =13/13, including exact aliases,
  lazy nonempty preservation, no raw fallback on invalid compressed
  inventory/manifest, canonical duplicates/depth/size rejection, partial
  or late-failed write, cleanup/actual retry; all synthetic temp files.
- Existing test_build.py eight tests pass with actual pinned repo.
  SDK35 type-check of actual default stub/common MeowCore and experiment
  adapter/generated declaration with fixture generated BuildConfig and
  Keep annotations succeeds. Not an Android APK or R8 verification.
- Run host JNI gate with cached dependencies and real pinned repo:
  CARGO_NET_OFFLINE=true MEOW_ANDROID_SOURCE=/path/to/pinned     python3 -B core/src/rust/test_geo_seed_jni.py
  JDK21 required (helper supports JDK compiler module if javac wrapper
  absent). No network calls, no actual Geo data or installed users.
- Ordinary Android service unit test GeoSeedExperimentTest is included
  in respective service JVM tests with the old GeoDatabaseFilesTest.
  The optional host subprocess example is host fixture only.

Raw actual public data values and codec-only prior size estimate in
README; not physical files available for these tests. First seed decode
adds one-off CPU/IO/native codec context overhead; existing nonempty
seed avoids cost. Need actual A/B signed APK sizes, decoder closure,
raw asset exact SHA manifests, Android first-start/retry, memory,
latency, I/O and real device validation before default activation.
No push, release or artifact activation by this lane.
