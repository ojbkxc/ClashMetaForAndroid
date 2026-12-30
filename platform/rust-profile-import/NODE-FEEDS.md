# Strict remote node-feed candidate

## Fetched dispatch increment (review candidate on 499d773)

The first stage below established direct preparation helpers without changing
the normal import dispatch. This separate increment adds only their
Fetched-origin normalization path, leaving the LocalFile/share and
installed-primary verification paths unchanged. Native mappings retain
priority even if malformed; recognized foreign node-only inputs terminate on
any bad row, incompatible option or size limit. Exactly one strict Base64
envelope may wrap a supported source. No complete foreign config or
provider-based config is approximated. The normal and primary-only paths
share the same final native gate and serialized-size bound. The dispatcher
reuses the parsed strict tree and never allocates the full runtime string
for the primary-only JNI return. Unsupported errors use the existing reason
contract; the current JNI import operation still fails atomically without
returning source or credentials.

Exact base 499d7735c8726e51ecbaa3e142474e02f5d06733. Full Rust offline
Debug/Release suites cover the original native/QR/policy tests, direct feed
Go-oracle fixtures and the new dispatch tests (raw, BOM, strict Base64 and
URL-safe folded envelopes, malformed mixtures, native precedence and bytes,
single nodes, and 4096/4097-row limits). Reduced actual host JNI fixture
exercises Fetched-only normalization, strict runtime check, LocalFile and
nested-envelope rejection. The existing pinned Meow validation-only fixture
now additionally demands identical direct/dispatch/primary-only bytes before
invoking the real validator. No Android build or actual VPN traffic is
exercised locally. Do not activate the increment until the pinned Meow
validation and reviewed integration tests pass.

## Original standalone preparation stage

This increment adds two standalone preparation entrypoints to the existing
Go-free migration crate:

* `prepare_remote_uri_list` accepts a homogeneous or mixed list of password-only
  HY2/AnyTLS links, including one native Base64 envelope. It preserves URI
  credentials, endpoints, verified certificate policy and representable
  parameters. The local-only Shared node marker cannot enter through this
  remote entrypoint. Unsupported schemes, malformed credentials, unknown
  parameters, duplicate query keys, explicit insecure TLS, unsupported ALPN,
  unsupported bandwidth spelling, invalid endpoint/port and over-limit lists
  fail atomically. The existing local QR conversion is unchanged.
* `prepare_singbox_nodes` accepts node-only sing-box JSON (one node, an array, or
  an outbounds object) in the HY2, AnyTLS, HTTP and SOCKS5 subset. It refuses
  full configurations, route/dns/inbound/log sections, unsupported protocol,
  ambiguous authentication, insecure TLS, transport/uTLS/REALITY extensions,
  nonintegral/ambiguous duration, unsupported UDP-only and out-of-bound options.
  A canonical static JSON tree must agree between the existing strict parser
  and JSON syntax validation; duplicate keys cannot overwrite authored data.
  Complete sing-box configurations are **not** supported by this path.

Both retain the existing deterministic node label and manual PROXY selector
generation for node-only feeds. They produce a candidate primary document plus
runtime privacy flags, not a live install receipt. The caller still owns the
original fetched bytes and must retain the previous validated profile until
transactional install success after exact pinned Meow final validation.
Errors carry only a fixed reason, optional node row number and known protocol
enum. No token, source URI, endpoint, or arbitrary error string is exposed.
The normal normalize() dispatcher and production APK/JNI are unchanged.

## Verification

Exact prior combined tree 4294558dee5cd933fdd62721795537bc4c90b770;
Cargo.lock unchanged (granit-parser 2.2.0 matches the actual Android FFI lock).
Actual baseline Go1.26.12 oracle executed using pinned Mihomo and YAML/v3.0.5
against the same synthetic inputs as tests/node_feeds_contract.rs. The URI-list
oracle uses unchanged native normalizeSubscriptionBytes, then performs only
the same generated-empty/identical AnyTLS authentication and integer port
normalizations as the existing local Rust share adapter. Sing-box is the
direct output of the actual native Go normalization. Both pass the original
strict preview gate, with runtime semantic JSON derived using actual
RustProfileCheck and Go YAML decoding. Both exact primary/runtime/legacy
target SHA-256 triplets match this candidate.

Test coverage includes duplicate/reserved names, Unicode/password escaping,
IPv6, explicit/default ports, preserved TLS/network options, atomic failure,
4096/4097 nodes, raw/Base64 variants, special source-marker refusal and
unaltered original normalize() rejection. Actual locked Rust1.100.1 debug and
release suites, Clippy warnings-as-errors and format checks validate the
offline stage. Actual pinned Meow final validation and Android execution are
not available here; no release or activation follows from static parity.

## Exact 6a52242 independent revalidation

Latest base 6a52242f2642bf4b1218727e07f61aaae1e26efa. Frozen earlier
patch SHA256 3d9f1d86abc6ba5bf2037b244a3063ff830eca6c47b55c679a06881e398c233a
was applied excluding lib.rs, then only direct exports/module declarations
and ImportKind variants were added. Existing native, Base64, local QR and
Fetched dispatch functions are identical to the latest base; regression
test explicitly requires Fetched URI/sing-box dispatch still reject.
No protocol, dependency, JNI, service, profile install or activation
changes.

Actual Rust1.100.1 locked offline Debug 36/36 and Release 36/36, zero
ignored/filtered/failed, strict Clippy and fmt passed. Seven direct
node-feed tests include the historical actual Go primary/runtime/target
SHA256 triplet fixture (all match); the relevant native Go conversion
sources remain unchanged between 32ed047 and 6a52242 (only unrelated
home catalogue/owner/load changes in that config package). An independent
new Go oracle was not rerun in this revalidation.

Added an isolated actual pinned Meow validation-only fixture:
    MEOW_ANDROID_SOURCE=/path/to/local/pinned/repo       python3 -B tools/test_pure_meow_node_feeds.py
The driver prepares verified immutable original FFI plus pure profile
dependencies and runs only the exact named direct helper validation test,
Cargo locked/offline. It asserts generated primary revalidates as strict
native and runtime bytes match; invokes actual crate validate_config on
synthetic supported node-only fixtures. No engine, controller/listener,
real credential, network request or actual subscription is started.
Local attempt reached verified prepare/attach and stopped before compile
(exit101): the locked lwip git checkout dab00c540cf0606fee14ddd99cfa6ec79d33681d
was absent from the local Cargo cache. Full fresh host FFI compilation
also requires platform build tools/dependency cache unavailable here.
The actual test is not yet passed; must run on the reviewed pinned CI
environment with locked dependencies pre-fetched before any dispatch
enabling. No local dependency cache substitution or assertion weakening.
