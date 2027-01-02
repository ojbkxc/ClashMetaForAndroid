# Offline Geo seeds for pure Rust ARM64

[bc59c150](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/53281312116)
compared raw and Zstd assets with the same decoder and opt-level z.
The unsigned APK changed from 19,866,462 to 18,835,652 B.
The earlier z build without the decoder was 19,859,298 B,
so the observed net reduction was 1,023,646 B across commits.
Meow grew 3,870 B compressed across those builds, including any build variance.

For the CI candidate use `-PcmfaEngine=rust -PcmfaRustNoGo=true
-PcmfaRustReleaseProfile=thin-lto-strip-z -PcmfaGeoSeedExperiment=true
-PcmfaGeoExperimentMode=zstd` without signing credentials. The release
verifier checks both original SHA-256 digests and sizes from build 200052.
The A/B workflow also accepts raw mode. Unflagged builds retain raw Geo.
The generator checks a fixed upstream revision against both files extracted
from the archived v2.0.5 Rust APK. No runtime download is required.

| Asset | Original B | Zstd B |
|---|---:|---:|
| country.mmdb | 7,671,268 | 3,224,903 |
| geosite.dat | 4,410,574 | 867,979 |

The manifest adds 294 compressed bytes. Each frame uses level 19, one thread,
explicit size and checksum. APK entries are stored for FD access.
The Rust installer selects existing aliases before invoking the decoder,
streams to a pending file and checks encoded and decoded lengths and hashes
before replacement. Keep user imports and the separate incompatible Meta
database intact. Verify cold start, low storage retry, alias handling and
upgrade on hardware before claiming device performance or compatibility.

## Historical experiment with the legacy database


The normal APK remains unchanged in functionality: offline Geo database assets
are raw, the existing alias/install and custom-import behavior is retained, and
the experimental decoder has no native declaration/export in ordinary builds.
The opt-in experiment is limited to the pure Rust APK and refuses recognized
signing inputs (including injected Gradle/CI credentials). The tracked
`release.keystore` alone does not activate release signing; no keystore
contents are read by this experiment. Both APKs must also pass the pure
inventory gate rejecting v1 signature files and APK v2+ signing blocks.
It does not change the package, ABI, version, release
workflow, engine, protocol, provider, or user data policy.

Two A/B cells enable the **same** Meow FFI (one native shared library), same
source, same Gradle inputs except asset representation and same runner. Both
use `cmfaGeoSeedExperiment=true`, with explicit `cmfaGeoExperimentMode=raw|zstd`
and verified prior APK path `cmfaGeoSeedSourceApk`. Unflagged builds use the
existing download and raw asset staging. There is no fallback or live Geo
fetch in the experiment. The comparator requires exact same non-Geo payload
and compression method for all ordinary ZIP members and validates both
experimental APKs' DEX/JNI/ELF closure. This test-only workflow is manual
dispatch only; no automatic build/release of the experiment is authorized.

## Pinned source and local verification

The source is the actual unsigned 9ae2a043 pure ARM64 APK from GitHub Actions
run 52714092958 (artifact 18226577087), SHA-256
`ae3b61d1e6ffe04623164a784dd0a34ba7ef96c67f1129a3a4344545337298ba`,
25,776,956 bytes. Its artifact was non-expired when verified; workflow
fails closed if unavailable or changed, not a moving latest download.

| Asset | Raw bytes | Previous APK ZIP compressed bytes | Experimental zstd bytes |
| --- | ---: | ---: | ---: |
| geoip.metadb | 8,595,934 | 4,286,807 | 3,578,910 |
| geosite.dat | 4,403,753 | 1,279,666 | 866,751 |
| Validation manifest | -- | -- | 494 |
| Encoded layer total | 12,999,687 | 5,566,473 | 4,446,155 |

The two real public Geo assets encoded on this host (zstd CLI 1.5.7,
level 19, single worker, checksum and explicit content size) and decoded
through the actual pinned Rust codec, exact raw SHA and byte equality:
geoip `6e9acfd264b5549e3fd39063150143b22d52f9209002c08c4cb9634ddd211b4c`,
geosite `bec00d6af03846c07318a7c362887d69d08530c4ea14979049138381d24c8ece`.
Existing source APK SHA and both raw members were independently verified.
The observed encoded-layer reduction is 1,120,318 bytes (~1.07 MiB),
**not** an APK size result; native additions, ZIP alignment and actual
non-Geo comparison still require two real rebuilt APKs.

Local tests on the combined candidate:
* Actual Rust 1.100.1 pinned codec Debug 7/7 and Release 7/7, actual reduced
  host JNI with -Xcheck:jni (FD span, size, exact digests, failure and ownership)
  and attached FFI lock package identity passed.
* Actual Kotlin service/installer JVM tests 13/13 including original raw
  installer, strict compressed manifest and host Rust subprocess. Ordinary
  service tests compile against SDK35; both opt-in/default adapter sources
  type-checked with SDK35 (generated BuildConfig and Keep annotation fixture).
* Generator 4/4, Geo comparator 6/6, default/pure gate 8/8, build script
  8/8 and current pure-workflow 3/3. The stricter ordinary verifier passed
  the actual prior unsigned 9ae2a043 raw pure APK. YAML and shell syntax
  checks passed; the experiment includes explicit locked fetch before
  offline static Geo codec/JNI fixture tests.
* DEX/ELF gate checks decoder absent in normal artifact and required with
  exact descriptor/export for both A/B cells. Source selection injects
  native method only under opt-in; the default compiled stub is non-native.

No Android Gradle/NDK A/B build or device installation was performed here.
The opt-in decoder is not a production feature; successful host tests do not
prove full ARM64 linkage, R8 output, ZIP packaging, first-start latency,
memory or CPU on an actual phone. Do not enable by default or publish until
real A/B package gates, first-seed/alias/retry behavior, and measured Android
device performance are accepted.
