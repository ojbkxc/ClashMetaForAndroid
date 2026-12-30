# Optional extensions — native/Web presentation adapter candidate

Predecessor: OPTIONAL-PLUGIN-UI-CANDIDATE.md and its pure Web plugin model
(frozen at 76c69863e4a7009d0e40c805100b753703a1ef01). This increment contains a
real DOM component, synthetic browser preview/acceptance and pure Kotlin
native presentation boundary. It introduces **no production entry,
transport, runtime, network, download, storage or authority**.

## Shared UI behavior

- Entry appears only when an authenticated host actually exposes verified
  read capability. Unknown/unsupported at initial render means hidden;
  verified empty/read-only differs from unknown. If authority disappears on
  an already-open page, clear labels/actions and show finite unconfirmed status.
- Existing WebUI theme tokens, no added framework/font. Two local filters,
  bounded ID search, one responsive list/detail component, finite localized
  captions, 48px targets, keyboard focus and Esc, permission-diff first in
  review dialog; exact hashes expandable.
- A real host-provided review callback is required to show actionable buttons
  outside preview. Click starts a scoped proposal, not authorization or
  operation. Neither the component nor DOM contains a downloader, write API,
  session.confirm call, native request ID or fake success. Preview permits
  only local review visualization, with an explicit synthetic banner and no
  confirmation-to-host button.
- Real authority must verify compatibility, signature, storage CAS,
  lifecycle, permissions and runtime. Only matching newer readback confirms.
  No automatic retry. Callback failure closes authority; user may reopen.
- Install/update remain inactive. Update of a disabled package remains
  disabled. Old/new package identity and permission differences are reviewed.
  Active/unknown cannot silently update/remove. Removal is revocation and
  manager tombstone, not a claim that every old file is physically purged;
  separate cleanup receipt required. Base software and saved rules unaffected.
- Five permission enums follow manifest owner; only rank_hint first runtime
  fixture expected. Data packs have no executable permission and require
  verified typed consumer; AIGX/credentials/network not implied.

## Authority mapping

Current installer Inventory(CatalogStamp revision + digest, records) with
Inactive/Disabled/Removed and exact InstalledInactive/UpdatedInactive/
UpdatedDisabled/Disabled/ReopenedInactive/RolledBackInactive/
RolledBackDisabled/Removed receipts. Runtime/typed data consumer must
independently verify activation state and current exact package/manifest.
Removed becomes catalog-only or no row; physical cleanup separate.

Future adapter constructs normalized private presentation DTO from a trusted
manager/catalog/runtime. It owns one authenticated owner + session, a
monotonic **view revision** (changes for runtime, capability or catalog
projection) and separate **durable inventory stamp** (revision + digest).
A new view invalidates stale review; inventory regression refused; conflicting
digest for equal inventory revision closes authority. Proposal includes both
stamps, owner/session, action, ID/kind, prior installation state, exact
old/new package/manifest SHA+version+signer and permission diff. Real host
must verify all again against the approved native commit.

Install/update/disable/remove and reopening Disabled require newer durable
stamp, differing digest and matching newer view readback. Enable of installed
inactive may advance only the view, but requires actual matching activation.
Explicit failure requires trusted fresh readback; uncertain commit is Unknown,
not replayed. One outstanding request; 256 nonreused request IDs per
authenticated view, no stale/foreign response accepted. A resolved host review
Promise without the exact proposal's authenticated pending/settled request ID
closes Unconfirmed rather than making the same action clickable again.
Explicit failed receipt with matching applied readback is contradictory and
closes for reconciliation, not a false failure or success. Installed and
catalog package identities each carry their own verified manifest kind/ABI:
core_wasm/core1_v1 or data_pack/data_v1. A mismatch is refused, not labeled
with a borrowed kind. Plugin ID grammar matches Rust v1 (each dot-separated
ASCII segment begins a-z, ends a-z/0-9, internal a-z/0-9/hyphen, total 1-64);
version is canonical u32 decimal triplet, signer ID is 1-64 lowercase ASCII
[a-z0-9_-].

Android native OptionalPluginPresentation.kt lives in design.model. Future
SettingsActivity/SettingsDesign adapter must use only accepted immutable
Snapshot and actual host review, own serial lifecycle and retire scope.
No extra JS engine, UI persistence or APK runtime dependency. No existing
app/settings changed. JS view not loaded by current main.mjs or deployable
static allowlist. Actual Android screen, localization resources,
production auth/API/IPC and device acceptance remain unverified.

## Reproduction

- node --test platform/web-ui/tests/plugin-model.test.mjs
- CHROMIUM_BINARY=/path/to/chromium python3 -B platform/web-ui/tests/plugin-view-browser.py --screenshots /optional/dir
- Compile OptionalPluginPresentation.kt and OptionalPluginPresentationTest.kt
  with current Kotlin2.1/JUnit4, JVM target21, SDK35 android.jar; run
  org.junit.runner.JUnitCore com.github.kr328.clash.design.model.OptionalPluginPresentationTest.

Actual candidate results: Node 21/21, Chromium158 seven scenarios (six
viewport/theme/font permutations + synthetic authenticated-view callback),
JUnit14/14. Browser server permits only six fixed local files, stops at end;
connect-src 'none'. Dimensions 320/360/393/412, landscape700x360, desktop1100;
font1–1.5, two themes, keyboard cancel/focus, exact digest expansion, no
horizontal clipping or external request, readonly/hidden and scoped review
without execution, stale review, authenticated pending, explicit failed result,
resolved callback with no request, and contradictory failure/apply readback. No fixture belongs in production bundle or APK.

Mobile distribution constraints from predecessor remain: no external dex/JAR/so
or permission bypass. Interpreter exceptions are not blanket approval; host
distribution must comply with actual channel policy. Apple, HarmonyOS and
Android capability must be verified before exposing execution. No automatic
plugin installation or background polling.
