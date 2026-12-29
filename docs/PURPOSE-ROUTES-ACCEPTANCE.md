# Local purpose route acceptance (independent services and legacy defaults)

This is the acceptance boundary for the UI/catalog migration. It is not
a claim that a service, account, website, endpoint, or geographic region works.
There are 92 persisted IDs: the original 86 and six new independent service
IDs. Two of the original IDs remain default categories; they do not represent
new network destinations.

## Required automated checks

Run the exact candidate checkout, not an old published artifact.

- `python3 -m unittest discover -s tools -p test_purpose_catalog.py -v`:
  checks all 92 IDs across Go, Kotlin and picker resources; compares the two
  explicit parent/child maps; checks the six independent provider partitions;
  rejects overlap; checks the frozen legacy 86-ID / 156-domain scope including
  exact-versus-suffix match types; confirms unique service labels in default,
  Simplified and Traditional Chinese locales; checks receipt/explanation text
  and privacy/confirmation source contracts. The legacy fingerprint is fixed
  from main `92666b1`; do not update it just to silence a failed test.
- Native config tests must execute the actual overlay builder, including:
  no settings, category-only default, one explicit child override, simultaneous
  categories, both clear orders, older saved categories, invalid group and stale
  fingerprint, existing subscription rules before the first MATCH, non-rule
  mode, and no unrecognized or shared-CDN/IP-only expansion.
- Service policy and Android model tests must execute the actual persistence
  and projection helpers: one explicit edit, no mutation of inherited child
  rows, unknown IDs rejected, profile/source/generation/revision mismatch
  rejected, search/category tabs read-only, explicit-versus-inherited state,
  unavailable/pending/loaded/inactive/reselect/conflict/unverified, clear-only
  offline recovery, exact readback after a confirmed save.
- Run the existing ARM64 Build Debug CI (unit tests and unsigned release
  build) on the candidate commit. Build/compilation evidence does not prove
  device operation or service reachability.

## Device verification (separate, not covered by static/model tests)

Use a controlled ARM64 device or emulator and synthetic subscription fixtures.
Do not use real account credentials, subscription links, tokens, or private
service screenshots. Do not use real traffic to certify geographic access.
Do not make production node changes. Verify policy/readback and compare
before/after rule list identity using authorized fixture data.

1. Open Routing under Rule mode with a fixture containing manually selectable
   eligible targets. Inspect all six new service labels and the two clearly
   named defaults. A clean profile inherits the subscription. Set AI default
   to fixture group A; only its unconfigured children inherit A. Set one child
   explicitly to B; its siblings remain on A. Save requires confirmation and
   waits for revision/generation/core receipt. Clearing that child restores A;
   clearing A does not delete any independently saved child setting.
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
   a save. Verify stale operations fail closed and UI reports saved/pending,
   invalid/reselect or unverified honestly. Loaded reflects installed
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
7. Check Chinese labels, two categories/leaf rows, long names, keyboard search,
   320/360/393/412 dp, font scale 1.0/1.3/1.5, dark/light, and accessibility
   descriptions. Keep service explanations even when space is tight.

The feature does not modify network protocol behavior, billing, traffic
accounting, access entitlements, or region restrictions. A successful load
does not imply a successful connection, measured latency/throughput, or
circumvention of regional access requirements.
