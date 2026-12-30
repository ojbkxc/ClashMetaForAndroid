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
