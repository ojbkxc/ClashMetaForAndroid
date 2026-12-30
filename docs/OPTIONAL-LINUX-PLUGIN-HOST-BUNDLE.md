# Optional Linux plugin tools: candidate delivery and install

This is an isolated **candidate**, not an Android/desktop product change,
plugin activation, release upload or startup integration. No plugins are
required to run the base software. Only GNU Linux ELF64 little-endian native
AMD64 (`x86_64-unknown-linux-gnu`) and ARM64 (`aarch64-unknown-linux-gnu`) are
considered. This does not claim compatibility with all older glibc releases,
musl, Magisk, Android or Windows/macOS. Test on each target before product use.

## Inventory, compatibility, provenance

Independent candidate bundles (version 0.1.0, exact source SHA in filename):

* `lxseek-plugin-host-linux-{amd64,arm64}-v0.1.0-<commit>-candidate.tar`:
  manager (metadata-only CLI) and worker binary. **Rank execution is not a
  CLI capability of this artifact**; the worker is only provisioned as an
  inert binary. No guest package or runtime activation.
* `lxseek-plugin-rank-host-linux-{amd64,arm64}-v0.1.0-<commit>-candidate.tar`:
  a **separate** explicitly selected offline rank CLI candidate (manager
  `rank-cli` feature, same worker binary). It has a separate kind, manifest,
  immutable slot, archive and exact digest. Never silently upgrade a metadata
  host or set a generic flag; the rank manager still requires a valid
  independently authorized package, reviewed inputs and worker hash, actual
  local-terminal approval for one invocation. No persistent activation,
  default guest, VPN or Web control.
* `lxseek-plugin-publisher-linux-{amd64,arm64}-v0.1.0-<commit>-candidate.tar`:
  separately chosen offline author tool, never implicit in host installation.

The only members are fixed `bin/...` paths, exact source `LICENSE`, and a
canonical `manifest.json`: schema1, GNU target, host version, contract ABI1,
worker wire LXWKIN01/LXWKOUT1 (host variants only), explicit
rank_cli=false for metadata host/publisher and true only for rank-host,
exact required binary feature set and pinned Rust1.100.1, source commit, mandatory
Cargo.lock digests, exact file length/SHA256/mode. No trust roots, catalogue,
private keys, guest packages, profiles/user data, credentials, startup files,
post-install scripts, setuid/setgid or network configuration. Exact source
commit and locked dependency graph are recorded; this is not an independent
binary provenance attestation. The manual workflow builds from a clean
exact commit with `--locked`, separate native runners, no signing or
publishing credentials. The existing plugin CI continues to prove capability
and execution details separately. If binary feature or worker wire changes,
review and bump this compatibility schema explicitly before delivery; no
silent feature widening.

Archive is deterministic canonical uncompressed USTAR (fixed sorted files,
uid/gid/time0, modes0700/0600, no names, dirs, links, extended headers,
compression bombs, duplicate/traversing entries or trailing data). Two
archives of the same inputs exactly match. ELF header, machine, PIE, real
entry-containing executable segment and expected GNU dynamic interpreter
are checked; this is native structural proof, **not a signature or safe-code
attestation**. No auto-download or automatic trust. The archive digest
MUST arrive through an independently authenticated trusted source together
with expected commit, kind, architecture and version. A checksum adjacent
to an untrusted download is not authenticity proof. No public catalog or
release signing is implemented. The source and dependency license/
redistribution obligations require review before external distribution,
including complete corresponding source access; a commit hash alone does
not satisfy all legal/provenance obligations.

## Explicit ordinary-user install (candidate)

After independent digest validation, user chooses a private XDG data
directory, e.g. explicitly creates one under their existing XDG data path:
`mkdir -m 700 "$XDG_DATA_HOME/lxseek-plugin-bundles"` (with XDG_DATA_HOME
set to an absolute canonical path). No default install location, no sudo,
no auto-start, no shell profile/current symlink/daemon or PATH change.
Use the repository's independently reviewed installer tool with Python3.11+
on GNU Linux. Example (variables provided by the user/trusted channel):

    python3 -B tools/plugin_host_bundle.py install \
      --kind host --arch "$ARCH" --source-commit "$COMMIT" \
      --host-version 0.1.0 --archive "$ARCHIVE" \
      --expected-sha256 "$EXPECTED_TRUSTED_SHA256" \
      --private-xdg-root "$XDG_DATA_HOME/lxseek-plugin-bundles"

For the optional rank CLI choose `--kind rank-host` explicitly and use its
own reviewed archive/digest. For publisher choose `--kind publisher`
explicitly and use its separate archive/digest. Installer accepts ordinary real/effective same non-root UID
only, an existing exact 0700 canonical directory, safe ancestry and native
architecture. No global path guessing, symlink following on selected root,
or arbitrary archive extraction. Stage exclusive 0700 directory and
fixed files using descriptor-relative O_NOFOLLOW/O_EXCL, owner/type/mode/
link-count/size/full-byte readback and fsync. Atomic Linux renameat2
RENAME_NOREPLACE publishes only new exact version+source slot; unavailable
atomic operation fails closed. No existing file or empty directory gets
overwritten. Readback repeats post-publish. Errors before publish retire
only verified owned stage entries; uncertain stage contents confined and
preserved. After publication uncertain readback/durability preserves slot,
fails and requires explicit verification, never retry/delete automatically.

Use identical arguments with `verify-installed` to verify an existing
slot after interruption. A newer source installs side by side; the prior
slot is not mutated and no automatic pointer or rollback/downgrade
selection exists. User explicitly selects exact reviewed path. This tool
does not uninstall old versions, create plugin store/trust, execute worker,
enroll keys, run guest or start services. Same-UID processes are trusted;
does not claim defense against a malicious same-UID concurrent process,
FD-passing or root. Independently review directory/session trust before
production use.

## Verification

    python3 -B -m unittest discover -s tools -p test_plugin_host_bundle.py -v

Tests use synthetic structural nonlaunchable ELF fixtures for malformed and
architecture validation, and actual Linux filesystem operations without
elevation for stage/readback, side-by-side upgrade, no-overwrite race and
interruption fault simulation. Exact native executable package/readback
and no-key help probes are in the distinct manual workflow
`plugin-host-bundle-candidate.yaml`. Never dispatch from a release pipeline.
Both native matrix jobs must pass independently. No release asset or Android
build/version is affected. Private manual artifacts have seven-day
retention; not published or rolled into the base APK.

Metadata-only hardening verification: 21/21 unit tests passed as UID1000, including actual
FIFO/symlink input and native no-overwrite rename. Actual prior independent
AMD64 Release binaries (manager 893,904 B; worker 1,814,048 B; offline
publisher 850,024 B) were also passed through ELF validation, canonical
fixture package, private installation, byte readback, refusal to overwrite,
side-by-side second slot and manager/publisher harmless help probes. Host
fixture tar2,754,560 B; publisher fixture tar890,880 B. Those binaries came
from different earlier lane snapshots; the temporary fixture used synthetic
source identities and is **not** a coherent source-bound product bundle.
No archive remains or was published. Workflow YAML/shell syntax checked;
neither current-source matrix build nor actual ARM64 native package has been
run here. Keep this distinction in status reporting.

Final caller-visible identity hardening: input lstat refuses nonregular
files/symlinks/devices before opening; nonblocking no-follow descriptor
must match full original metadata and stable before/after FD metadata and
caller-visible path. All staged member readbacks return stable device,
inode, owner/group, link-count, mode, size and mtime/ctime stamps, check
all names and stamps again (including earlier-read members), and anchor
caller-visible root/slot/bin identities after final reads. Same-byte inode
replacement is not success. Before rename compare exact written and read
stamps; after rename verify full original file identities and the visible
slot. Read-only verify-installed performs the same final fence; it never
repairs. Cleanup preflights every recorded owned entry before removing any;
unknown stages/replaced files or moved directories are retained and
reported as requiring explicit verification, not retried.

Archive creation itself writes a private sibling exclusively, fsyncs
and verifies full stable bytes before RENAME_NOREPLACE, then checks the
actual visible output file identity/bytes and parent after promotion.
A partial unknown stage never becomes the requested final archive;
uncertain publish never deletes/replaces visible output. Nonroot fixture
tests deterministically exercise root, slot, bin, same-byte binary and
archive-output replacements after readback, input swaps before open/
during read, in-place mutation, pre-open device refusal and partial
archive writes. They use ordinary test mock wrappers around real
filesystem operations only; no production race/test hook. Host is not
claimed safe against arbitrary hostile same-UID races after the final
observation.

## Explicit rank-host candidate increment

Host metadata-only and rank-host manifests are separate discriminated
variants, validated independently: manager local-cli versus rank-cli,
worker worker, exact unchanged ABI/wire and lock metadata. Source admission
checks rank-cli expands only to local-cli + rank-execution and manager
links the supervisor-only execution dependency (no worker/VM or fixture
features in manager). Manager feature-mode help markers are checked from
bounded binary bytes to catch accidental reuse of a stale Cargo output;
this is a sanity check, not proof of trusted code or a signature. The
manual workflow copies each separately built manager before the other
feature mode can overwrite the common target binary. Actual installed
native help probes confirm whether rank-once is exposed, and both variants
use byte-identical worker from the same source. Test-only guest and
installed-host-fixture executable are built separately, never copied to
or installed from the candidate archives. The manual workflow requires
actual signed **synthetic fixture** publisher prepare/detached assemble/
verify, approved native PTY rank-once through installed worker, durable
readback, no-overwrite checks and metadata coexistence from the reviewed
driver `tools/test_installed_rank_host.py` before candidate artifact upload.
The redacted receipt must exactly bind architecture, source commit, archive
hashes, installed executable hashes, guest/source/test hashes and all nine
real local CLI tests. An actual older distinct rank-host archive is not
supplied by default, so no older-rank upgrade verified claim. This workflow
depends on the separately reviewed, test-only installed-host-fixture patch;
no fixture feature is enabled in distributed manager/worker/publisher.

Local increment tests: 23/23 actual UID1000 passed. Actual previously built
native AMD64 metadata manager 941,048 B (6caa3027...), rank manager 1,115,752 B
(7301388f...), same worker 1,814,048 B (28e06bc9...) passed private distinct
fixture slot/readback and feature-specific actual installed help. Fixture
metadata tar2,795,520 B, rank-host tar2,979,840 B. Those inputs are previous
lane artifacts in a synthetic source-identity test, not coherent signed
main artifacts. No guest invocation claimed from this test; actual
installed signed owner/worker fixture verification is a separately reviewed
lane. No manual workflow dispatch or actual ARM64 matrix result yet.
