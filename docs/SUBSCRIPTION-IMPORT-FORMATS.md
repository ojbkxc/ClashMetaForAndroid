# Subscription import formats

Primary profiles downloaded via HTTPS or imported as local files are detected locally, before the existing staging validator and atomic profile installation. No conversion service is contacted and the original subscription source URL remains the refresh identity. Existing HTTPS restrictions, same-origin redirect policy, certificate validation, profile/provider validation and metadata handling are unchanged.

- **Native Clash/Mihomo YAML or JSON**: preserve the exact original bytes, including rules, proxy groups, DNS settings and provider declarations. Native encrypted profiles still use the existing core parser.
- **Base64-encoded native YAML/JSON**: unwrap standard or URL-safe Base64 and preserve the decoded configuration exactly.
- **Plain share-link lists, or standard/URL-safe Base64 share-link lists**: recognize known schemes, including SS, SSR, VMess, VLESS, Trojan, Hysteria, Hysteria2 (hy2), AnyTLS and TUIC, using the pinned Mihomo converter. SSR nested encoded fields are validated and canonicalized without altering their decoded credentials. A node-only list has no supplied routing policy; the generated profile has a single manual PROXY selector and terminal rule. Labels are kept where valid/unique, or deterministically disambiguated.
- **Pasted installer links**: the add-subscription panel accepts clash://install-config?url=..., clashmeta://install-config?url=... and flclash://install-config?url=... with one encoded HTTPS subscription URL. Wrapper display/interval data is not trusted; this does not register the FlClash scheme or open another app. HTTP, file URLs and nested wrappers are not accepted by this input.

Share-list conversion is bounded to 8 MiB and 4096 nodes; ordinary native configuration parsing keeps its existing behavior. A mixed unsupported, malformed or partial list is rejected, not silently shortened. Full foreign configuration semantics (e.g. arbitrary Xray or sing-box routing), provider-specific extensions and advanced transport options not representable by the embedded converter are not promised to work. SSR uses the existing core adapter; this does not alter its protocol behavior or guarantee server reachability.

The tests use synthetic share links and credentials, verify exact staging, preservation, reserved-name handling, malformed/duplicate cases and real core adapter construction without connecting to proxy servers. Subscription tokens and downloaded node credentials are not included in documentation, tests or new diagnostic messages.

## Additional local node-list formats

The converter also recognizes plain or Base64-wrapped:
- Shadowsocks SIP008 v1, basic legacy Shadowsocks JSON objects/arrays, and simple Outline dynamic JSON keys. A node's authentication and endpoint are retained; provider-specific counters, IDs and display metadata do not become an account/plan identity.
- sing-box node-only outbound JSON, Xray/V2Ray node-only outbound JSON (legacy single-server/single-user and current flat settings), and arrays of independent node-only Xray exports. Common supported leaf protocols and ordinary TLS/TCP, WebSocket and gRPC combinations map into the existing Mihomo adapters. Unrepresentable TLS identity, transport parameters, chaining, local policies, DNS, arbitrary groups, and full foreign routing configurations fail closed rather than being discarded.
- Common **node-only** Surge and Quantumult X text lists, and basic Loon positional node declarations. The text reader does not execute scripts, import external lists, apply rewrite rules or accept complete foreign configuration files. Advanced options outside the field-for-field subset are rejected.
- Pasted remote-profile URLs for sing-box, v2ray/v2rayN/v2rayNG, Hiddify, and Outline's HTTPS-based dynamic access keys, in addition to the existing Clash-family links. This is local input normalization, not ownership of other apps' Android intent schemes.

Conversion preserves explicit endpoint and authentication information, does not synthesize privacy/transport tuning or grant new trust, and does not claim equivalent routing semantics for a full foreign configuration. Import/update still stages and validates with the embedded core before replacing an existing profile. All new examples use synthetic values; no third-party subscription credentials are embedded.

Reference formats: [SIP008](https://shadowsocks.org/doc/sip008.html), [sing-box outbounds](https://sing-box.sagernet.org/en/docs/configuration/outbound/), [Xray outbound](https://xtls.github.io/en/config/outbound.html), [Surge policies](https://manual.nssurge.com/policies/overview.html), [Quantumult X sample](https://github.com/crossutility/Quantumult-X/blob/master/sample.conf), [Loon node configuration](https://nsloon.app/en/docs/Node/), [sing-box remote profiles](https://sing-box.sagernet.org/en/docs/clients/general/), [Hiddify URL scheme](https://github.com/hiddify/hiddify.com/blob/main/docs/app/URL-Scheme.md), [Outline keys](https://github.com/OutlineFoundation/developer.getoutline.org/blob/main/docs/vpn/management/dynamic-access-keys.md).

### Validation receipts

Import first validates source-authored credential values. In particular,
an explicitly requested VLESS Reality share link without a public key must
fail instead of being converted to ordinary TLS. Missing share-link
authentication and malformed Reality keys are reported before installation.
The native Hy2 password remains optional where the underlying native format
permits it; explicitly disabled native Reality fields are not mistaken for
an enabled mode. Compatible sing-box node exports retain explicitly
provided integer Hy2 bandwidth values and integral-second AnyTLS idle
session settings; unsupported values that cannot be represented are
rejected, not rounded or silently dropped.

Recognized invalid rows report a bounded one-based index (within the
source node list), protocol from a fixed allowlist and a localized reason.
Neither the URI nor source name, raw parser message, account credential
or token is displayed. Errors in enclosing format/structure or unknown
core validations continue to use a generic format message. Failed
validation does not install an incomplete profile.
