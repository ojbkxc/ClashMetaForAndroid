# Unified v2.x release: offline preflight (candidate, not a publisher)

The stable Android release remains the only Latest channel. It has one canonical
Go APK, its checksum, one distinctly named manual Rust preview APK, and its
checksum. Do not add automatic Rust version markers, rename APKs, change the
package/signature, modify v2.0.3, or change the Android updater to accept desktop
payloads. A complete desktop candidate consists of six portable archives, two
Windows core-only executables, eight corresponding sidecars, and the desktop
SHA256SUMS.txt: 17 files. A complete combined release therefore contains 21
exact role-allowed names.

## Add-only first attachment

1. Freeze the actual current stable release identity (tag commit, release ID,
   metadata, original four full asset IDs/digests), Latest identity and preserved
   v2.0.3 identity. Download and verify all original Android assets canonically,
   retain backup and preserve original signed-pair receipt. Do not mutate tag or
   original assets.
2. Build all six desktop architectures from the same exact commit as the
   stable release. Verify actual successful workflow jobs, immutable artifact
   IDs and ZIP digests, archive manifests/binary headers, internal bytes and
   checksums. Cross-compiled platforms remain explicitly unexecuted. Do not
   upload an older desktop-vX.Y.Z package and relabel it as same-source.
3. Obtain the reviewed release attachment authorization; all repositories,
   release routes and version-role names are fixed. Stage the 17 verified local
   files and independent byte receipt. Do not reuse old desktop asset IDs or
   delete the older desktop prerelease; it remains available as an archive.
4. Revalidate stable/latest/preserved/source identity before any mutation.
   Upload only new desktop-role names to the existing stable release ID.
   Record each successful upload's exact ID, state, size, digest, canonical
   URL. Failure or interrupted/lost receipt is not successful.
5. Revalidate original Android four asset IDs+digests and complete merged
   21-name set. Independently download by each new asset ID and by the exact
   unauthenticated canonical HTTPS URL with bounded retry/readback. Verify bytes,
   sidecars and desktop-only aggregate sums; also reverify the original four
   public Android assets, Latest, preserved v2.0.3 and original body. Preserve
   the stable release body verbatim on this first attachment (markers untouched).
   A separate reviewed notes edit can follow success if required.
6. If any check fails, only delete new desktop IDs whose ownership is proven
   from the exact receipts and a fresh current release snapshot. Refuse to
   mutate if the old stable tag, metadata, original Android assets, foreign
   asset or unknown upload changed; retain backup and report partial state.
   Recheck before each deletion. GitHub has no atomic release transaction;
   a read/write concurrency window remains.

## Future refreshes

The signed Android pair is **always four files**. Do not simply replace its
all_public whitelist with 21; that would change signed-pair receipts and
potentially delete desktop assets. A role-aware release refresh must explicitly
partition APK and desktop assets, freeze a complete previous-release lease,
prepare independently proved replacement receipts, retain all backups, validate
all role/source identities and exact public readback, and never allow an
Android-only refresh to remove a desktop sibling. Use a separately reviewed
publisher/workflow with concurrency and ownership gates; keep the current
Android publisher fail-closed on a combined release until that work is
implemented and tested. This candidate does not change any active workflow or
publish anything.

The offline module checks exact role inventories, metadata, byte sidecars and
add-only rollback plans. It does not itself authenticate workflow provenance,
APK signatures, native binaries, live CDN bytes, or grant release permission.

## Local evidence preflight CLI

`python3 -B tools/verify_unified_release_preflight.py --packet-dir ./evidence --bt /path/to/android/build-tools --out ./local-attachment-plan.json`

The input directory has a strict `packet.json` (see synthetic test fixture for the
metadata schema), `signed-pair.zip`, `unsigned-go.apk`, `unsigned-rust.apk`, exactly
four actual readback files under `public-android/`, and six original Actions ZIPs
named `desktop-{platform}.zip`. The caller obtains those bytes and API snapshots
through an independently authorized read-only collection; no credentials or
external instructions belong in the packet. The sign and desktop run/job/attempt
metadata must correspond to the exact same commit, with the desktop publish job
absent or skipped. The preserved v2.0.3 release metadata remains part of the
lease.

The CLI checks local ZIP digests, member allowlists, original Android file bytes
against both the signed pair and canonical URL metadata, and reuses the existing
full Android signature/payload verification. The desktop inner archive check
requires the preceding strict packager verifier; it refuses if that independent
candidate has not yet been integrated. Native-smoke flags must agree with
successful actual platform steps; cross-compilation is recorded separately. A
headless manifest additionally requires the actual Linux GUI-free dependency
and runtime check. The output file is created once and contains a deterministic
21-role audit plan (four originals and 17 planned additions), with explicit
`preflight_only=true`, `public_release=false`, `publish_authorized=false`, and
`live_recheck_required=true`. It never writes repository or release state,
changes tags, signs an APK, or authorizes network publication.

The offline tests inject deliberately synthetic APK/archive verifiers only
inside the test process; the CLI has no option to bypass real verification.
Synthetic orchestration tests are not native binary/signature evidence. The
saved API snapshots cannot prove they are still current or themselves
authenticated by a live GitHub request. A future live publisher must obtain
fresh authoritative metadata and perform all independent readbacks and guarded
rollback described above before acting.
