# Offline desktop provenance for a future unified release

The current unified v2.0.4 already contains 21 assets. This independent adapter
does not modify that release or the original Android updater/publisher.
It verifies only the new exact same-source six-platform desktop provenance,
which can be supplied to the separately reviewed combined replacement model.
It neither authorizes publication nor proves Android provenance, backup
validity, public bytes, desktop GUI/TUN, OS signatures, or device behavior.

## Independently authenticate evidence first

The operator must independently obtain GitHub API run metadata, exact-attempt
job list and complete six-artifact list for one successful build-only
`release-rust-multiplatform.yaml` run of the selected main commit in
`ojbkxc/ClashMetaForAndroid` (repository ID 1258010764). Do not reuse
846d297 or f449 candidate bytes to label a 90cc9f4/newer release. Download
the six exact artifact IDs from that run and check outer archive SHA256 as
listed in independently read metadata; do not execute any artifact binary.

Keep the packet directory restricted to `run.json`, `jobs.json`,
`artifacts.json` (exact raw JSON response objects), and
`desktop-<label>.zip` for all six labels. Complete list wrappers must include
`total_count` and `jobs` or `artifacts` respectively; no pagination
omission. The separately supplied, independently trusted `pins.json` has:

- schema 1, repository, repository_id, version (e.g. 2.0.4), exact 40-hex
  source, integer run_id and run_attempt;
- metadata_sha256 map of each of the three exact response file hashes
  (bare 64 lower hex);
- artifacts map with exactly linux-amd64, linux-arm64, windows-amd64,
  windows-arm64, macos-amd64, macos-arm64. Each row has the exact positive
  artifact id, size_in_bytes and `digest` (`sha256:<64 lower hex>`).

Pins are an external trust prerequisite; generating them from an untrusted
packet is not validation. The adapter is deliberately offline and cannot
authenticate a caller's independently obtained pins, nor prove current
GitHub state. A later combined gate must perform its own fresh authenticated
readback and accept only the exact same source and staging bytes.

```sh
python3 -B tools/verify_desktop_artifact_provenance.py \
  --packet-dir /private/desktop-evidence --trusted-pins /reviewed/pins.json \
  --version 2.0.4 --source <exact-source> --run-id <exact-id> --attempt <n> \
  --out /private/new-provenance-receipt.json --desktop-out /private/new-desktop-stage
```

The adapter fails closed on wrong source/run/repo/attempt, publish job not
skipped, incomplete/extra/duplicate artifact identity, wrong metadata or
archive pin, unexpected outer member (including directory/link/encrypted
entries), and any inner archive or sidecar disagreement. It copies only
bounded exact pinned inputs into a private temporary directory before
parsing and never extracts arbitrary names or runs executables. Reuses
`verify_unified_release_preflight` and strict existing
`package_rust_desktop.verify_packaged_manifest`: source/version/upstream pin,
payload inventory and hashes, native architecture, Windows standalone exe
identity, Geo and Wintun receipts. The reviewed release matrix requires
Linux amd64/arm64 and Windows/macOS amd64 native smoke; Windows/macOS arm64
remain cross-builds. Linux actual native website/region/history and GUI-free
steps, Windows Wintun verification, pinned engine checkout, Geo fetch,
package and upload steps must have succeeded. Change that explicit matrix
only after review of an actual revised workflow, not to make a bad run pass.

Output is a new local receipt with publish_authorized=false, public_release=false,
device_verified=false, desktop_gui_verified=false, live_recheck_required=true,
plus the exact 17 desktop role/size/hash rows and native build proofs.
The staging directory is optional and must be new, outside the evidence
directory; each staged file is rechecked. Caller must compare staged inventory
again when combining with a separately verified Android pair and old 21-asset
backup, not accept an arbitrary JSON receipt as authority. No remote changes,
installer, code signature, plugin, or production permission is introduced.

Tests use actual packager/manifest verifier on six synthetic architecture-header
archives and synthetic GitHub metadata; no real binary or network is used.

```sh
python3 -B -m unittest discover -s tools -p test_verify_desktop_artifact_provenance.py -v
```
