# Narrow DNS profile compatibility candidate

Exact baseline 5032c6cf18a3b33755fc939f7f05cd3a53d009a0. This is not
general DNS compatibility or a bypass of the current profile allowlist.

## Verified source boundary

Pinned Android Meow e182554db37682b81204f56c4960fec6e677ef6e
(`core/src/main/rust/meow-android-ffi/src/engine.rs::engine_dns_block`)
always sets DNS enable=true, no external listen socket, enhanced-mode=fake-ip,
fake-ip-range=28.0.0.0/8, and fills missing/empty nameserver/default-nameserver
with its built-ins. The production Android host passes captive-portal=false
and profile DNS, while the existing host validation path uses the upstream
default captive-portal policy; its exact started configuration therefore
requires an independent validation fixture with that policy disabled.
The existing profile-dns.patch removes failure-triggered builtin fallback.
Nothing in this parser change modifies native plumbing, routes, resolver
transport, system settings, listener behavior or fallback.

Pinned meow-rs 5ace53975cb654b8d26b7359bbe7390cb2c7ef61
(`crates/meow-config/src/raw.rs`, `dns_parser.rs`,
`crates/meow-dns/src/upstream.rs`) parses explicit ordinary untagged UDP/TCP
IPv4 upstreams with default port 53. The pinned old Go Mihomo
d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0 has the same elementary parse
(`config/config.go::parseNameServer`). It de-duplicates equivalent entries,
so this subset refuses duplicates rather than changing order/cardinality.
The old Go application `native/config/process.go` preserves an explicitly
enabled profile's supplied nameserver/independent node-resolution list, but
when disabled uses its own builtin policy. Old enabled profile defaults
include redir-host, 198.18.0.1/16, and some fake-IP filter entries; Meow's
Android plumbing and defaults differ. An omitted dns.ipv6 also inherits
different top-level semantics. Never make these differences silently active.

## Accepted shape (all required unless marked optional)

* enable=true, ipv6=false, enhanced-mode=fake-ip, fake-ip-range=28.0.0.0/8,
  fake-ip-filter explicitly empty. These agree with fixed plumbing or avoid
  unverified/default differences; no user-authored setting is overwritten.
* nameserver, default-nameserver and proxy-server-nameserver: each an explicit
  nonempty list of at most 64 canonical unicast IPv4 literals or untagged
  UDP/TCP literal addresses, optional canonical nonzero port, no equivalent
  duplicates. Refuse unspecified/reserved/multicast/loopback/link-local and
  the Android fake-IP range. No hostname bootstrap, ambiguous URI spelling,
  route tags, fragments, credentials or query options.
* Optional listen="", respect-rules=false, prefer-h3=false,
  use-hosts=true/use-system-hosts=true, fake-ip-filter-mode=blacklist,
  fallback=[]; all match the no-change supported boundary.

Native input bytes remain exact and the same authored DNS values/order are
retained in canonical runtime JSON. No DNS configuration is manufactured,
simplified or moved around. DNS policy maps are explicitly excluded:
Meow RawNameserverPolicy is order-sensitive IndexMap, while the existing
strict JSON intermediate does not preserve map insertion order. Also reject
nonmatching mode/range/listener, domain filters, DNS routing, DNS detours,
encryption/hostname bootstrap forms, nonempty fallback, advanced options,
empty upstreams, and unknown values. These are **unsupported here**, not
claims about all upstream Meow capabilities. Do not advise users to remove
or weaken their authored DNS/security/routing policy merely to connect.

A recognized unsupported DNS section returns a fixed `dns_options` code,
not any raw source/endpoint. Existing old Go fixture `dns:{enable:false}`
continues to reject; the historical Go guard receipt remains profile_options
and the more specific pure_preview code is recorded separately. Its
original primary bytes, and old Go recovery access, are unchanged.

## Validation limits

Focused locked offline Rust tests assert exact native/runtime/proxy/rule
bytes, wrapped preservation, rejection of omitted/forced values, list
bounds/duplicates and unexpected fields. Existing legacy corpus counts,
Go-only format rejection, source invariants and other parser tests remain.
The actual pinned Meow host fixture must verify matching ordinary DNS with
startup-equivalent captive-portal=false, using only reserved documentation
IP literals and no queries or engine startup. Validator and static source
inspection are not device proof or promises about resolution, cache/host
environment, DNS policy or network availability. No actual subscription,
user profile, TLS/transport security behavior or release is modified.

## Fixed field diagnostics (e2789308 candidate)

Admission is unchanged. The generic Rust contract still reports
`dns_options` through `ImportError::code()`; only the private UI-facing
diagnostic reports one of eleven finite codes. These identify the first
recognized failing category, not all errors: enable, enhanced-mode, fake-ip
range, listen, IPv6, filter, main/default/node resolver list, policy, or
generic DNS settings. Unknown keys, values, resolver URLs, credentials,
domains and raw parser errors never enter the diagnostic. This is a
compatibility rejection, not evidence of a network failure.

The original JNI op 1/2 remains raw normalized primary or null. Private ops
9/10 perform the same bounded primary-only normalization once and return
byte 0 + exact nonempty primary (at most 8 MiB) or byte 1 + a fixed ASCII
DNS error (or generic format). Op 3 now returns the same finite field
diagnostic for installed primaries. Kotlin accepts only exact finite codes,
rejects malformed/oversized/unknown frames before creating a storage temp
file, writes only bytes after the success marker, and erases the buffer.
An older component returning null or an unknown frame cannot be treated as
an imported profile. No second normalization, write retry, or fallback
engine is introduced. The original profile/install transaction and previous
usable subscription are preserved on rejection.

Further compatibility requires actual pinned validator and paired Go
semantic fixtures, not acceptance based merely on RawDns having a field:

- The FFI enforces its in-process resolver with fake-IP reverse domain
  mapping (engine.rs 605–635, 777–852). It strips the listener and sniffer.
  The actual Android TUN reader handles only IPv4 UDP DNS packets;
  TCP/53 flows are not implemented by that DNS path (tun2socks.rs
  297, 392–439, 924–987). DNS upstream address family, AAAA response
  permission and Android VPN address family are distinct.
- The core does model other ranges, resolver modes, filter patterns and
  encrypted DNS (meow-config/src/raw.rs 1276–1328,
  dns_parser.rs 379–399, 581–679, 680–853; meow-dns/src/upstream.rs).
  That is not proof that current Android or old Go behavior is equivalent.
  For each candidate, compare exact authored/effective DNS and
  rules, live resolver setting receipt, and old Go interpretation before
  enabling it. Different defaults, implicit bootstrap, filter matcher
  ordering, cache lifetime, or hidden system resolver use are blockers.
- Host tests should use only reserved IP literals and synthetic domain
  labels: enabled/disabled and omitted options, each resolver list,
  policy/filter conflict and malformed entries, exact TLS endpoint/identity
  preservation, storage rollback, IPv6-disabled/unknown states, and range
  overlap rejection. Verify actual startup-equivalent FFI transform with
  captive portal disabled; the old nativeValidateConfig path defaults that
  policy differently, so native parser success alone is not a device
  startup receipt. Do not enable any unsupported field or change the user's
  DNS choices to avoid a validation failure.

The reduced JNI JVM test exercises the actual parser adapter under
`-ea -Xcheck:jni`; it does not load the Android VPN runtime or issue DNS
requests. Full pinned native Android and device validation remain separate.
