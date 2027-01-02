# Combined new-tag create-only release candidate

For a new stable version greater than 2.0.4 and build >200050, this controller
only creates a new draft, uploads exactly the four signed Android files and
17 verified desktop files to that newly owned draft ID, and finally changes
that exact draft to public/Latest after separately verified readback.
It contains no DELETE, tag rewrite, replacement, old asset clobber or cleanup
operation. Existing v2.0.4, v2.0.3 and desktop-v2.0.4 are mandatory preserved
identities, and every other existing release is also protected. Historical
desktop tag/source discrepancies are preserved as exact observed fields;
they are not normalized or used as evidence of the new build.

The four CLI phases require separately reviewed manual workflow
combined-create-only.yaml (not installed here):

* plan: read-only exact product main, successful standard dual-tag sign-only
  run/attempt with replace-existing=false, independently pinned pair
  artifact and both unsigned source proofs, strict APK signatures/payloads/
  package/version, actual six desktop build-only provenance and independent
  metadata/archive pins, new tag/release absent, old snapshot. Produces
  canonical plan.json and SHA; does not mutate.
* stage-draft: explicit --confirm-stage plus approved --plan-sha, reconstruct
  identical exact plan, single create POST, strictly owned new draft ID,
  exact before/after old/draft/Latest/tag/source rechecks around every upload.
  Upload IDs are recorded locally, all21 actual draft/API bytes read back.
  Emits stage.json and plan.json. Unknown response leaves draft unchanged
  thereafter; no retry or cleanup. The workflow should upload these exact
  two files as CMFA-create-only-stage-SOURCE-RUN-ATTEMPT.
* verify-draft: different job/runner in same run, successful staging and
  exact upload step receipt; independently download immutable stage artifact
  by ID+ZIP SHA, reconstruct all21 same-source proof, re-read exact current
  draft ID and all draft/API bytes. Emit verified.json as immutable
  CMFA-create-only-verified-SOURCE-RUN-ATTEMPT. Only GET/download operations.
  GitHub draft metadata may require authorized push-capable token; if the
  read-only job cannot access its draft, stop and obtain approved permission
  rather than bypassing verification.
* finalize: separate explicit --confirm-publish, prior successful stage+
  verifier run and both immutable artifact proofs, approved independent
  verified.json SHA. Reconstruct exact plan and read all21 private bytes
  freshly, then a single PATCH of the owned new draft to published/Latest.
  No older release mutation. Verify exact new tag/source/Latest, all21
  public/API bytes and checksums and every old immutable snapshot after.
  Unknown publish response means stop and inspect; never retry or delete.

Prior workflow job display names: stage-draft, verify-draft; upload step
names: Upload staged draft receipt, Upload independent draft verification.
Existing sign/publish/replace, partial release and updater gates remain
untouched. A draft can be unpublished and incomplete after a crash, but it
cannot be confused with a completed public generation. Old canonical
downloads remain intact. No live operation was invoked by this candidate.
