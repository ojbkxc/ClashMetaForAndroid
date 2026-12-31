# Test-only installed rank host end-to-end fixture

This fixture validates the **separate rank-enabled** host archive
(`kind=rank-host,rank_cli=true`) through the independently built installer.
It refuses to relabel a metadata-only `kind=host,rank_cli=false` archive as
rank-capable. Publisher archive stays independently selected. Host and
publisher packages contain only their exact reviewed executables, license and
manifest; no fixture key, guest, user input, trust catalogue or test binary.

Build the test executable from the same exact checkout as the reviewed
candidate archives, with pinned Rust 1.100.1 and locked dependencies:
```sh
cargo test --locked --offline --release \
  --manifest-path platform/rust-plugin-manager/Cargo.toml \
  --target "$TARGET" --no-default-features --features installed-host-fixture \
  --test local_cli --no-run --message-format=json
```
Select the single actual compiler-artifact for target `local_cli` of kind
`test` with an executable field, verify its exact digest independently.
This special feature is for the test harness only; the actual rank-host
manager executable uses only `rank-cli`, worker only `worker`, publisher only
`offline-publisher`. Existing normal CLI tests keep the original Cargo
binary path. The installed-host fixture has an explicit additional named
test (9 total) to prevent accidental substitution of the ordinary test
binary. In the special fixture there is no Cargo binary fallback.

With exact archived and normalized same-source guest artifacts supplied by
the trusted build workflow, call:

```sh
python3 -B tools/test_installed_rank_host.py \
  --bundle-tool /absolute/reviewed/plugin_host_bundle.py \
  --arch "$ARCH" --source-commit "$COMMIT" \
  --rank-host-archive "$RANK_ARCHIVE" --rank-host-sha256 "$RANK_SHA" \
  --publisher-archive "$AUTHOR_ARCHIVE" --publisher-sha256 "$AUTHOR_SHA" \
  --metadata-host-archive "$METADATA_ARCHIVE" --metadata-host-sha256 "$METADATA_SHA" \
  --guest-wasm "$GUEST_WASM" --guest-sha256 "$GUEST_SHA" \
  --guest-source "$GUEST_SOURCE" --guest-source-sha256 "$SOURCE_SHA" \
  --test-executable "$TEST_BINARY" --test-sha256 "$TEST_SHA"
```

The source argument is the exact same-checkout guest `src/lib.rs` for this
test's signed manifest source-file binding, not a claim of complete
corresponding-source or compiler provenance. Same-source builds, pinned
toolchain/locks and actual archive source verification are separately
recorded by the candidate workflow. SHA values must come from the independently
verified build artifacts, not arbitrary downloads.

The driver creates an independent private synthetic installation root;
checks bad directory/installed-file permissions, duplicate install refusal
and exact recovery readback; installs the actual archives; passes their
manifest-verified binary digests to tests; and re-verifies all actual
installed bytes after the tests. The special test invokes the **installed**
publisher for prepare, compares the exact detached signing message, signs
only inside the test executable with the public fixture key, checks bad
signature rejection, then invokes actual assemble/verify. No private key
file or persistent trust enrollment is created outside the temporary test
fixture. The actual installed manager performs real PTY-approved install,
rank-once and unchanged catalogue readback, actual worker execution, denial,
non-TTY, invalid digest, wrong permissions, changed-then-restored aggregate
and trust, disable/reopen. Native ranking remains unrelated; this is not a
live VPN test or a release signature.

Same-source metadata-host and rank-host coexistence is not an upgrade test. When the metadata archive is supplied,
the receipt also records its independently verified archive SHA and actual
installed manager SHA; metadata and rank-host must use identical verified
worker bytes before and after the fixture. Omitted metadata produces explicit
null hashes.
If available, provide a **real older** reviewed rank-host with distinct
source commit using all three flags
`--previous-rank-host-archive`, `--previous-rank-host-sha256`,
`--previous-rank-host-source-commit`. The driver installs and independently
verifies both exact slots before/after, with no overwrite, no automatic
selection and no mutation of the previous slot. Without an authentic prior
archive the receipt explicitly reports that upgrade was **not** verified.
Do not manufacture an earlier commit/manifest to claim upgrade success.

The optional Linux candidate workflow now exposes
`verify_previous_rank_host` (default **false**). When explicitly selected,
it verifies the same-repository successful main run **52849972905**, source
`96714f84551f92fea8f667efb27eb97a23b45967`, AMD64 artifact **18281891248**
and ARM64 artifact **18280254215**, against independent hard-pinned GitHub
ZIP and rank-host TAR SHA256 values. A full exact-source checkout proves
the earlier commit is a strict ancestor; expired, missing, altered or
unrelated artifacts fail this opt-in gate rather than falling back.
Only the selected prior TAR is staged privately, never uploaded or
executed. The existing fixture installs and reads back both distinct
inactive slots, refuses overwrite, then executes only the newly built
host. The legacy receipt key `previous_rank_host_upgrade_verified`
denotes **immutable slot coexistence**, not an in-place upgrade,
previous-host execution or state migration; the separate evidence records
those latter claims as false. This is not production signing or release.


Only the redacted JSON evidence, approved candidate archive and checksum are
eligible for CI artifact retention. Never upload the test harness, public
fixture test signing material, fixture trust/catalogue, source test copies,
temporary synthetic .lxwp, or synthetic aggregate. On failure the driver
retains only its independently created private test subtree for investigation;
never touches existing user installations. No real user data, credentials,
network access, kernel VPN changes, publication or automatic activation.

## Measured local Linux amd64 fixture

Pinned Rust 1.100.1, native non-root Linux amd64. Actual locked/fmt/Clippy
checks passed. The independent installed-host fixture test executable
contained nine tests; all nine ran successfully using explicit installed
paths and digest verification. A separate execution of the explicit-path
marker without fixture environment failed closed, rather than falling back
to a Cargo-built executable.

For this local-only test a clean **source-subset snapshot**, not an
upstream main/release commit, was recorded at
`6f2694aae283987ccf952ff3e9e5a68da3cbb6fa`. The distinct rank-cli,
metadata-only and publisher executables were locked/offline compiled
from those exact crate sources (the later snapshot commit changed only
the receipt driver), and the previously verified exact worker and guest
bytes were reused. All three raw POSIX tar candidates were created,
independently verified, installed into the fresh private fixture root,
and verified again after the actual installed publisher and manager tests.
The fixture receipt recorded:

| Local-only archive | Bytes | SHA-256 |
| --- | ---: | --- |
| Rank host | 2,979,840 | `673448376e6de46876bf980de4953fd2389570a09b64ef99e878d1677c8d795b` |
| Metadata host | 2,754,560 | `b821998b05e8630a398fadf67dd8fb5d5bf4cd95ad48f0136e950b785c243262` |
| Publisher | 645,120 | `bdc562a637d05eef493d2a89573fdc160890ab63b72497cf34887a8c03b2d43e` |

Actual installed-manager SHA values were
`67052759c7564452abb7ed9b4d490d0f585002e96a1ea75124cbc097a57e1a29`
(rank) and
`93e2ff2e270ba29823595e65ea5a506899efc427f2235ee5d086d71e31d878c7`
(metadata). Both hosts' identical independently verified worker SHA was
`28e06bc9c4e0a05781fc3e0458c7659865ba3b1f35fd11cb43d458a1370d1637`.
The actual installed publisher SHA was
`9a87ad955fe13fb2cfa0a7b75540831f585274acc3202beeb03667c012357b28`.
The test-only executable and synthetic guest were never included in a host
archive. Actual publisher prepare/detached-fixture-sign/assemble/verify,
installed rank PTY and isolated worker with unchanged Inactive receipt,
permissions refusal, duplicate-install refusal and exact recovery
readback all passed. Metadata coexistence was verified. The actual prior
rank-host upgrade was **not** tested, no production trust was enrolled,
no live VPN was tested, and nothing was published. The complete same-main
dual-native-architecture workflow remains the subsequent release-candidate
quality gate; this local fixture evidence is not a deployment claim.
