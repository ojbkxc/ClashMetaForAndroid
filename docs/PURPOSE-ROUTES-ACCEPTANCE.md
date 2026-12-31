# Local purpose route acceptance (configured routes, service library and websites)

This is the acceptance boundary for the UI/catalog migration. It is not
a claim that a service, account, website, endpoint, or geographic region works.
There are 92 persisted IDs: the original 86 and six new independent service
IDs. Two of the original IDs remain default categories; they do not represent
new built-in network destinations. A separate opt-in custom website key is
`website:<host>`; it never becomes a built-in service ID.

## Required automated checks

Run the exact candidate checkout, not an old published artifact.

- `python3 -m unittest discover -s tools -p test_purpose_catalog.py -v`:
  checks all 92 IDs across Go, Kotlin and picker resources; compares the two
  explicit parent/child maps; checks the six independent provider partitions;
  rejects overlap; checks the frozen legacy 86-ID / 156-domain scope including
  exact-versus-suffix match types; confirms unique service labels in default,
  Simplified and Traditional Chinese locales; checks receipt/explanation text
  and privacy/confirmation source contracts. Verify the configured-first or clean-profile service view,
  all three tabs, verified receipt focus, local-only service icons, target search,
  exact-host validation and custom
  website policy limits in addition to the unchanged built-in catalog. The legacy fingerprint is fixed
  from main `92666b1`; do not update it just to silence a failed test.
- Native config tests must execute the actual overlay builder, including:
  no settings, category-only default, one explicit child override, simultaneous
  categories, both clear orders, older saved categories, invalid group and stale
  fingerprint, existing subscription rules before the first MATCH, non-rule
  mode, and no unrecognized or shared-CDN/IP-only expansion. For explicitly
  configured websites, verify exact DOMAIN placement before local service rules
  (but after original pre-MATCH rules), no subdomain/suffix expansion, the
  independent 32-entry limit, canonical IDs, invalid entries and stale identity.
- For the gated Rust candidate, run `RustLocalPolicyServiceTest` and
  `RustPurposeReadbackTest`. Check the website rows against the same request
  sent to JNI, including target fingerprints, child overrides, sorted exact
  hosts and the ordered service rules just before local apps and MATCH. The
  offline fixtures cover all 92 IDs and 32 custom hosts. The native compiler
  remains responsible for the authored prefix. These checks do not enable
  production routing or replace live controller and device verification.
- Service policy and Android model tests must execute the actual persistence
  and projection helpers: one explicit edit, no mutation of inherited child
  rows, unknown IDs rejected, profile/source/generation/revision mismatch
  rejected, search/category tabs read-only, explicit-versus-inherited state,
  unavailable/pending/loaded/inactive/reselect/conflict/unverified, clear-only
  offline recovery, exact readback after a confirmed save, and custom website
  add/edit/clear, including offline removal and full-map readback. Reject the
  33rd custom entry while allowing edits/removal of existing ones.
- Run `LocalPurpose200043CompatibilityTest` against the frozen 200043 policy
  shape (including a pre-fingerprint historical record). It exercises the actual
  generated policy codec and restart/readback with independent synthetic profile
  files. This is a JVM codec/format test, not Android AtomicFile or process
  lifecycle instrumentation. `LocalPurposeOperationStateTest` covers delayed
  receipts, conflicts, no replay and bounded polling; `LocalPurposeInteractionTest`
  covers the actual target index/entry gate and search at 20, 500 and 4096
  offered nodes. Desktop JVM timings are diagnostic only, not Android latency.
- Run the native WebSocket identity refresh tests for ten consecutive conversions
  of the same synthetic subscription, including a 200043 binding; verify actual
  endpoint, authentication or authored identity changes still require
  reconfirmation. Verify different source identities remain isolated. Tests must
  not contact live proxy or account servers.
- Run the existing ARM64 Build Debug CI (unit tests and unsigned release
  build) on the candidate commit. Build/compilation evidence does not prove
  device operation or service reachability.

## Device verification (separate, not covered by static/model tests)

Use a controlled ARM64 device or emulator and synthetic subscription fixtures.
Do not use real account credentials, subscription links, tokens, or private
service screenshots. Do not use real traffic to certify geographic access.
Do not make production node changes. Verify policy/readback and compare
before/after rule list identity using authorized fixture data.

1. Open the dedicated Routing page at the fixed trailing end of the region row under Rule mode; verify the entry disappears in Global/Direct mode. Use a fixture containing manually selectable
   eligible targets. Inspect all six new service labels and the two clearly
   named defaults in the service library (or tap Add/Edit from configured routes). The initial view shows configured routes when present; a clean profile opens
   the editable Common tab directly; Configured and All remain available on the
   same page. Check both themes offline. Scroll between app logos and the
   AI and streaming defaults. Check that no tint carries over after recycling.
   Verify different icons for Gemini and Google, and for QQ Music and WeChat.
   Saved sites such as mail.google.com and maps.google.com have product icons.
   An unknown site or a lookalike such as google.com.example.org gets the
   generic website icon. Search
   from the library and choose an eligible target using its searchable picker.
   Press Save and apply; do not treat a picker selection as a save. A clean profile inherits the subscription. Set AI default
   to fixture group A; only its unconfigured children inherit A. Set one child
   explicitly to B; its siblings remain on A. Save requires confirmation and
   waits for revision/generation/core receipt. Clearing that child restores A;
   clearing A does not delete any independently saved child setting. The top-level
   Restore all defaults action (in the page's more menu) confirms and clears only the active profile overlay
   in one compare-and-set write, never the subscription or another profile.
   With a test profile, combine Hong Kong and Banks. Check that a public
   homepage such as www.hsbc.com.hk is distinct from www.hsbc.com. Confirm
   the full hostname is visible before saving. Switching to Mainland China
   keeps the Banks category. Search for a different region by alias or host,
   clear the search, then clear both filters with All. Verify no writes
   occurred. Save a fixture route for one preset and verify a single row
   in Configured, including after refresh and in offline recovery. At the
   shared limit of 32 saved websites, editing and removing that row still
   works. Never sign in to a bank or make a live banking request for this test.
2. Repeat for Video default. Search by provider name and documented aliases
   across all categories, including while an unrelated chip is selected.
   Search/filter/refresh only change the displayed catalog, never selections.
   The Configured view, counts, and offline recovery operate on explicitly
   saved records, not all inherited display rows.
3. Verify existing subscription rules (including REJECT/DIRECT) before MATCH
   retain their original identity, ordering, targets and priority. The local
   overlay is opt-in, finite and supplemental. Shared hosting/CDN, unrelated
   domains, and IP-only traffic remain governed by the existing subscription.
   Confirm that no default appears in global/direct mode as an active route.
4. Switch modes, replace the fixture config, change the profile/source or
   selection while the sheet is open, remove the target group, and interrupt
   a save. Verify that a same-revision refresh does not invalidate a picker, but a
   changed revision or generation does. A lost Binder result must never replay
   the write. Verify stale operations fail closed and UI reports saving,
   saved/pending, loaded, invalid/reselect or unverified honestly. A newly
   added custom website should immediately switch to Configured and highlight
   the corresponding row after an exact receipt. A canceled or rejected
   operation must not highlight a fabricated saved row. Loaded reflects installed
   supplement readback, not evidence of a connection matching it.
5. Disconnect and use offline recovery. Only saved records are present; each
   clear is confirmed, requires matching compare-and-set state, and never
   starts VPN automatically. Search cannot expose an inherited-only row for
   removal. After clearing the last saved route, reconnection is manual.
6. Inspect safe, synthetic policy and receipt outputs. The local per-profile
   policy and native/service/UI receipts must not serialize the raw subscription
   URL, token, config contents, credential, or resolved server address. Source
   and generation are identity digests; group labels are supplied by the
   configuration and are not network endpoints. Arbitrary names are not
   evidence that a service is reachable.
7. Use the custom website form with fixture host `www.example.com`. Confirm that
   `website:www.example.com` is the only matching local website ID, its route is
   visible in Configured, and the target chooser can search eligible nodes without
   changing the active proxy group's selection. Test exact vs subdomain matching
   using synthetic config/rule objects, not actual DNS or HTTP traffic. When a
   built-in service also matches the hostname, the custom exact rule has local
   priority; an earlier original subscription rule still wins.
   - Accept an ASCII DNS hostname with at least two labels, total length ≤253,
     labels of 1–63 letters/digits/hyphens (no leading/trailing hyphen), terminal
     label containing a letter. Wire IDs use strict lowercase. The input can
     normalize ASCII case; wire decode must reject noncanonical IDs.
   - In the native policy and on-disk wire schema, reject URL, IPv4/IPv6, port,
     slash, query, wildcard, trailing dot, empty
     label, Unicode/space within hostname, a numeric-only final label, reserved
     final labels local/localhost/internal/lan/home/test/invalid, and overlong
     names. Include a 63-char label and 253-char total boundary; reject 64/254.
     In the website editor only, accept an ordinary HTTP(S) URL such as
     `https://www.example.com/path?fixture=1#anchor` and show its exact hostname
     in the confirmation. Reject userinfo, malformed or non-HTTP(S) URLs. Clear
     transient raw URL input on dismiss and prevent keyboard learning,
     autofill, screenshot or log disclosure of the pasted string.
   - Verify 32 accepted distinct website IDs and rejection of the 33rd, while
     permitting existing edits/deletes. A canceled operation saves nothing.
   - Verify no custom hostname is transmitted for icon loading, search,
     new diagnostic events, telemetry, or another profile. Existing runtime logs
     of actual traffic remain subject to their normal privacy controls. The hostname necessarily exists
     in the local policy/receipt and generated exact match rule. Never paste
     secret-bearing URLs or production credentials in the field or reports.
   - Clear custom rows offline one by one; confirm the saved map changes only
     by the explicit removal (including built-in settings remaining unchanged).
8. Check Chinese labels, two categories/leaf rows, long names, keyboard search,
   320/360/393/412 dp, font scale 1.0/1.3/1.5, dark/light, and accessibility
   descriptions. Keep service explanations even when space is tight.

The feature does not modify network protocol behavior, billing, traffic
accounting, access entitlements, or region restrictions. A successful load
does not imply a successful connection, measured latency/throughput, or
circumvention of regional access requirements.

## Save troubleshooting

The profile diagnostic journal now records only bounded numeric
`PURPOSE_ROUTE_STAGE` values: request, identity conflict, target validation,
storage/readback, verified persistence, reload request, and runtime load.
No domain, node name, subscription token or credential is recorded.
A saved policy with an unconfirmed reload remains pending; it is not reported
as an active rule. A readback failure leaves existing displayed rows read-only
until a new verified snapshot is obtained.
