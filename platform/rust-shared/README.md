# Shared source-only Rust helpers

Small pure functions shared by crates in this repository use explicit relative
`#[path]` modules rather than pulling in unrelated optional runtime dependencies.
Consumers build from the complete repository; these private crates are not
published independently. Public API, security semantics, and existing tests of
each consumer remain authoritative.
