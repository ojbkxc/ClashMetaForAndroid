# Pinned DNS fallback-filter.geosite gap characterization

This is an opt-in test scope, not a production compatibility claim. The pinned
Mihomo source `d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0` implements GeoSite
fallback-domain matching; pinned Meow core `5ace53975cb654b8d26b7359bbe7390cb2c7ef61`
preserves the unknown key in the raw extra map but uses only the literal domain
trie and IP gates. Do not change an existing user's configuration, reject a
previously accepted profile, or remove this field as part of this test.

`tools/fixtures/fallback_geosite_fixture.py` independently stages the identical
tiny synthetic protobuf and YAML for each CI process, records lengths and
hashes, and uses no downloaded data. Go's existing configuration test binary
executes its actual parser and fallback-domain matchers; the ordinary native
suite skips this fixture. The extra Go step uses the pinned app checkout/module
replacement and existing build cache, with no proxy startup or configuration
application. The single rust-profile-migration candidate reuses the existing
pinned Android adapter lib-test build, then invokes exactly the new probe.
The Linux x86_64 seccomp wrapper denies socket creation, connect, bind,
and send, checks that denial is enforced, and closes inherited file descriptors.

The Rust core-only test loads the actual synthetic GeoSite category and proves
the normal GeoSite rule matches, then uses the pinned native in-memory
`rcode://success` and `rcode://name_error` clients with TXT queries in the
resolver's generic forwarding path. These are synthetic response messages
before transport exchange, not tests of actual DNS servers, Android import
or data plane. The literal-domain fallback must return NXDOMAIN; the GeoSite
domains currently reach the primary and return NOERROR. Go's generic TXT
forwarding does not use its fallback matcher, so do not compare Go TXT packets
against these Rust results or claim total DNS parity. This characterizes the
fixed source gap, not the intended future result.

Execution receipts must contain the exact single passing test name on each
lane; a missing assertion, failed sandbox or changed source must fail closed.
No actual test result is claimed until both native fixture runs succeed.
A future shared-core correction must add real GeoSite domain-gate support,
prove scope/ordering and attribute/inversion behavior with synthetic data,
and update the common pinned core/CLI and Android adapter jointly.
