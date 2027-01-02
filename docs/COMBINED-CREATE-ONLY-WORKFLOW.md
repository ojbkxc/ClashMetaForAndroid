# Combined create-only manual workflow request

Current request is exactly v2.0.5/build 200051. No workflow dispatch is
included. The controller never deletes any asset/release, rewrites an old
tag, replaces an existing release or retries an unknown write. New tag must
stay absent from before draft creation through draft verification until the
single final publication PATCH. If a same-source tag appears earlier, it
could be foreign; fail closed rather than adopt it.

The canonical UTF-8 JSON request is encoded as base64 and separately
approved by its exact SHA256:

{
  "schema": 1,
  "source": "<exact main v2.0.5 source SHA>",
  "go_source": "<run>:<artifact>:<inner APK SHA>",
  "rust_source": "<run>:<artifact>:<inner APK SHA>",
  "sign_run": "<standard dual sign-only run>:<attempt>",
  "pair_proof": "<signed pair artifact>:<ZIP SHA>",
  "desktop_pins": { "...": "strict verify_desktop_artifact_provenance trusted pins" },
  "desktop_pins_sha": "<canonical desktop_pins JSON SHA>",
  "plan_sha": "",
  "plan_run": "",
  "plan_proof": "",
  "stage_run": "",
  "stage_proof": "",
  "verify_proof": "",
  "approved_verify_sha": ""
}

Canonical JSON uses sorted keys, UTF-8, no ASCII escaping, compact separators,
no newline (publish_dual_release.canonical). desktop_pins.metadata_sha256
must independently bind canonical JSON of exact run metadata, attempts jobs
response and run artifact list, and the 6 pinned archive ID/digest/size
receipts. The helper fetches read-only, compares those independent pins,
downloads exact ZIPs, and runs the unchanged strict artifact provenance
verifier. It never derives trusted pins from freshly fetched bytes.

This is deliberately one unique three-run workflow chain, attempt=1 only:

1. First workflow run / plan, both confirmations false. Read-only actual
   all21 proof and preserved prior release metadata; upload plan.json and
   independently receive exact immutable artifact ID and ZIP digest. External
   operator reviews canonical plan bytes and approves plan_sha.
2. Next run / stage (confirm-stage true only). Request includes prior
   plan_run RUN:1, plan_proof ARTIFACT:ZIP_SHA, plan_sha. Exact prior read-only
   successful run verified. Create private new draft in stage-draft job
   (contents:write), upload exact21 and verify all bytes. Upload immutable
   stage/plan receipt bundle. Separate verify-draft job uses contents:read,
   independently downloads same-run exact stage artifact by ID/digest and
   re-downloads all draft bytes. It uploads immutable verified.json. If draft
   GET needs permission unavailable in that read-only job, stop; do not
   weaken or skip.
3. Next run / finalize (confirm-publish true only). Request additionally
   includes stage_run RUN:1, stage_proof ARTIFACT:ZIP_SHA, verify_proof
   ARTIFACT:ZIP_SHA and independently approved canonical verified JSON SHA.
   Both prior successful stages, exact artifacts, same source, exact run
   numbers and all bytes verified again. Single final PATCH on the owned new
   draft, then exact new public/Latest/tag and all21 canonical/API checks.

A failed/disabled/intervening/retried run blocks this one-shot chain; no
restart/reset or adoption path. A separate reviewed reconciliation would
be needed. Old v2.0.4, v2.0.3 and desktop preview plus any existing release
metadata, tags, IDs, sizes and digests remain exactly protected. This tool
does not independently download all old public bytes; its preserved claim
is explicitly metadata/IDs/digests only, not new old-public byte verification.
No old release is mutated or deleted.
