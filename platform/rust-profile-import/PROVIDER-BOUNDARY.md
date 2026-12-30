# Provider compatibility: current and future boundaries

The historical Go fixture `native-provider.config` contains a **declaration
only**, not a validated or loaded payload. Its original SHA-256 and historical
`profile_options` error are preserved. The pure Rust gate now distinguishes
exact top-level `proxy-providers` / `rule-providers` declarations with the
`provider_options` reason. Android translates only that finite code into
a compatibility message. It does not evaluate names, URLs, paths, or payloads
and never fetches a provider or enables it. Dangling `use` and `RULE-SET`
references without provider declarations continue to fail ordinary group/rule
validation. Current profiles with provider dependencies should continue to use
the Go build; do not delete the providers or rewrite the routing rules.

## Why a native parser option is insufficient

Pinned Meow 0.34.1 at 5ace539:
- `crates/meow-config/src/raw.rs`: native proxy-provider metadata includes
  vehicle type, path/payload/URL, filter and exclusion, health check, header,
  download proxy, dialer and overrides. Group `use` and inclusion/filter
  metadata have distinct semantics; static membership is not an equivalent
  substitute. Rule providers independently declare behavior, format and source.
- `proxy_provider.rs`: file paths are resolved under an explicit provider
  cache root; absent containment root is rejected. HTTP providers may update
  caches; remote external plugin execution is disabled. Inline providers
  cannot refresh. `rule_provider.rs` describes cache-first load and supervised
  refresh, generation-fenced atomic cache writes, rule payload semantics.
- Current Android `ProfileStorage` retains cached Go provider files for an
  unchanged subscription source; `RustEngineRuntime.start` instead loads a
  private runtime home, not the installed profile directory. The temporary
  runtime config is deleted after start. A file provider cannot be enabled
  just by allowing its keys, or by pointing the engine at installed user
  data. Neither the old fixture nor pinned static validator tests prove
  provider payload admission or cache lifecycle.

## Candidate progression, not enabled

1. Start with explicit local `type: file` only, an authorized profile
   snapshot and profile-contained relative paths. Prove exact path
   representation and rooted traversal with no symlinks, absolute paths,
   parent escape or ambiguous aliases. Bound individual/aggregate payload
   size/count, parse strict separate proxy/rule payload schemas, pin
   descriptors and exact digests (not just stat/canonicalization). Reject
   unsupported filter/override/format/rule fields; do not flatten or silently
   discard anything.
2. Bind a generation to profile/source identity, exact primary digest,
   each normalized path, payload digest/size and provider declaration
   semantics; stage copies into an isolated private Rust runtime directory,
   never overwrite or delete the installed Go files. Reverify identity before
   publishing. Protect same-source refresh and different-source separation;
   interrupted staging must leave the previous valid config and provider
   data intact. Define no-follow open and durable commit/recovery with the
   actual Android owner lock. Never expose raw credentials in logs, Binder
   or UI.
3. Prove actual pinned validator accepts the exact staged copy, verifies
   all declared provider groups/rules and does not omit required payloads.
   Compare Go and Meow ordered rules and provider membership using synthetic
   file fixtures; check changed and missing payloads, rules, group membership,
   mode and error recovery. Preserve providers/rule sets themselves, not just
   a snapshot of flattened nodes. Require device profile lifecycle and
   runtime receipts before enabling anything.
4. HTTP provider fetch, headers, cache staleness, interval, update,
   authentication/cancellation, plugin and fallback semantics are separate
   higher-risk work; remain unsupported. No automatic downloads or real
   subscription inspection in this fixture.

`tests/provider_boundary.rs` proves current rejection for file, HTTP and
inline declarations through all pure importer entry points. Its synthetic
read-only file-lifecycle snapshot demonstrates identity invalidation on
source/primary/payload change and rejects simple path escapes and symlinks
without modifying the primary, importing a provider or writing runtime data.
This helper is **test-only**, not race-safe production containment. It never
runs a listener, network request, proxy or Meow process.
