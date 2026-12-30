# Legacy Go installed-primary compatibility corpus (test only)

Exact baseline 7f2071f944ff9f7664e4dd1ee2037c2e88d0e675 (Go build
200047 source). The Go native config importer/converter, credential checks,
foreign/text adapters, historical Rust preview guard, and pinned converter
privacy patch are unchanged from reference 32ed0470eed9f1113f1980deb10df9b99f11b395.
The Mihomo submodule remains d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0.
This is a reproducible source-level oracle with the project's patched pinned
Mihomo, actual Go 1.26.12 and YAML v3.0.5; it is not a real old signed APK
or a device migration receipt.

All input is deliberately synthetic. The Go test writes ordinary synthetic
inputs to its temporary staging directory, executes the actual
normalizePrimarySubscription (not Rust-local-share), validates the old
native raw parse/authentication gate, and reads its exact output bytes.
A second normalization must preserve those bytes. The final checked-in
test compares only to the frozen fixtures; it never regenerates them.
No fixture is downloaded, no external provider is fetched (provider input
is checked only for native raw recognition), no proxy or engine is started.

The legacy Go helper's actual RustProfileCheck result is recorded for
all eight untouched primaries. For accepted cases, the old prepared YAML
is parsed with actual Go YAML then canonical JSON-marshaled, and the old
static target fingerprint map is independently serialized. Exact SHA256
receipts are in tests/fixtures/legacy_go/manifest.json. The pure Rust test
checks the identical original installed primary, the semantic runtime
digest and old target fingerprint digest; acceptance is static only.

| Old primary fixture | Historical strict preview | Pure installed-primary guard |
| --- | --- | --- |
| Native minimal static YAML | accepts | accepts, exact runtime/target digests |
| Legacy converted HY2 URI | node_options | node_options |
| Legacy converted AnyTLS URI | node_options | node_options |
| Legacy converted mixed URI list | node_options | node_options |
| Legacy converted sing-box node-only export | accepts | accepts, exact runtime/target digests |
| Legacy converted SIP008 export | protocol | protocol |
| Native static profile with DNS option | profile_options | profile_options |
| Native profile with local provider declaration | profile_options | provider_options (precise rejection) |

The old ordinary Go URI converter really emits string-valued ports and
other fields such as empty fingerprint/obfuscation/bandwidth placeholders;
the old AnyTLS URI output also emits duplicated authentication. These are
NOT corrected or discarded in this corpus. New fetched-source conversion
fixtures prove only the separate, recognized and representable source
subset. They do not establish that the installed bytes of the original
Go user already pass the pure profile gate. Strict failure preserves
unsupported old documents. Never silently rewrite arbitrary native
profiles or assume a converter produced an installed profile solely
because an old-shaped field exists. A production migration still needs
verified provenance and user-safe preservation/rollback, plus actual
installed Android profile and engine validation.

Run the Go comparison with the normal project pinned, patched Mihomo
development checkout:

    cd core/src/main/golang
    go test -tags 'cmfa no_easytier no_zerotier no_naive' ./native/config -run '^TestLegacyRustUpgradePrimaryCorpus$'

Run the Rust corpus in a locked offline host checkout:

    cd platform/rust-profile-import
    cargo test --locked --offline --test legacy_go_primary

All other old static/URI/import policy tests remain unchanged. Still missing:
real same-package/signer Android Go -> pure -> supported Go rollback with
Room, installed/pending profile, account binding, active selection and
mode preservation; device engine validation; authoritative recovery of
interrupted installation. The fixture does not alter production parser,
data plane, database schema, profile storage, user state, network, or
release settings.

## Pinned Meow validation-only extension (09eef514)

The existing host loader workflow now copies only the two strictly accepted
old primary fixtures after checking their exact historical SHA-256 receipts.
It adds one validation-only test to the same verified temporary Meow FFI
crate, same immutable upstream patches and locked dependencies, one Cargo
invocation total. This test invokes the actual pinned Meow validator with
the precise checked installed-primary runtime bytes; it never starts the
engine or accepts the six rejected fixtures. An actual rejection remains
a test failure, not permission to skip or convert that old primary.

On exact main 09eef514 the prior profile parsers, staging and transaction
crates and old source converter remain unchanged from the tested 7f2071f
baseline (only unrelated live load accounting changed in the Go config
package). Local tests verified the seven receipt/materialization cases,
formatting, YAML and actual immutable FFI preparation + locked pure
attachment + exact two-fixture assembly. The local cache does not include
the pinned lwIP git dependency; the full Meow validator test for these
two fixtures has **not** been run locally. CI must show all four exact
named host validation/controller receipts with no failures or ignored
tests. No larger dependency build, production wiring, APK signing or real
Android upgrade/rollback is performed by this extension.
