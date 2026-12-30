# Optional signed plugin packages and private installation (candidate)

Baseline 76c69863e4a7009d0e40c805100b753703a1ef01. The optional
`lxseek-rust-plugin-package` crate consumes the separately reviewed
`lxseek-rust-plugin-contract` manifest, with actual Ed25519 verification
(ed25519-dalek 2.2.0, strict verification and weak-key refusal). It does
not contain WASM execution, a network downloader, an activation lease,
permissions broker, CLI/server/Android integration or signing private
keys. Neither Android base APK should depend on this crate, its cryptography,
manifest crate or WASM host. The Go edition remains unchanged. Linux
64-bit host private-file store tested on the current Linux host; store APIs
are only compiled on Linux. Other OS/platform storage is not implemented
or advertised. The signer/manifest/frame code is portable Rust.

## Portable independent package v1

One opaque file `<plugin-id>-<canonical-version>.lxwp` (suggested distribution
name only; never derive authority or installed path from the filename).
No ZIP, decompression, shell, symlink, scripts, arbitrary path or archive
extraction. A producer supplies the canonical v1 UTF-8 manifest bytes
(precisely the common contract's field order and canonical serialization),
exact WASM module or inert data payload, and detached Ed25519 signature.

| Offset | Field |
|--:|--|
| 0..8 | ASCII LXWP + 00 01 00 00 |
| 8..12 | big-endian u32 manifest length, 1..65536 |
| 12..16 | big-endian u32 payload length, 1..16777216 |
| 16..80 | raw 64-byte detached Ed25519 signature |
| 80.. | exact canonical manifest followed by exact payload |

The manifest itself limits actual core WASM to 2 MiB; data_pack is at
most 16 MiB and has no invocation entrypoint. Frame length must equal
80 + manifest_len + payload_len exactly; extra/truncated/ambiguous input
is rejected. No allocation/parse of unbounded length. Signature message
is the fixed domain bytes `lxseek-plugin-pack-v1\0` then exact manifest
bytes; the manifest commits to the exact payload length and SHA-256, ABI,
identity/version, resource ceilings, capability declarations, signer id,
license identifier and source digest. The full serialized frame has its
own SHA-256. Signature verification is against an externally selected
trusted source, never a key supplied by the pack. Signer id and plugin id
must match the source's fixed key and allowlist; empty allowlist denies.
The host owns trusted source provisioning, key revocation, trust snapshot
version, and authorization. Do not trust a self-reported hash, by itself,
as approval. Store also binds actual signer public-key digest so a same-name
key replacement cannot silently update the installed package. A reviewed
key-rotation trust migration is a future independent operation, not an
implicit downgrade or source switch.

`manifest_signing_message` supplies public signing bytes, not any private
key. Release tooling must use its own protected signing environment and
return a detached signature. `assemble_verified` reconstructs exact
pack bytes and performs real admission. Publish the artifact, SHA256SUMS,
publisher key fingerprint/channel and reviewed legal/license/source
commitments independently of the APK. The package layer verifies signed
identity and bytes; a license string/source hash in a manifest alone does
not prove redistribution authorization or correspondence to source. Catalog
delivery and trust-root enrollment are separate reviewed host operations.
No publisher/private key was generated, accessed or used except the
deliberately public deterministic synthetic test key. Do not trust that
fixture key in any real host.

## Single-authority private Linux store

Existing canonical operator-owned 0700 root, protected ancestors, fixed
0600 files, no symlink/hardlink-follow or alternate path. Same UID or root
is the trust boundary of the private store; this is not protection against a
compromised trusted local account. Existing `catalog.lock` is protected by
one OS file lock for the lifetime of the store. Host owns a single
lifecycle/approval lock around short admission and edits; lock order:
host lifecycle/approval lock -> store lock. Release both before long
execution. No guest, remote user, AI tool or Web page receives direct store
access. Pack objects are immutable content-addressed regular files
`pack-<exact-sha256>.lxwp`. Repeated install verifies/copies only authorized
bytes. Catalog is authoritative, never an inferred installed state from
file presence; pack orphans alone are not executable.

One canonical bounded `catalog.json` (local schema 2) records a revision,
verified immutable kind/ABI, identity/source,
signer actual key digest, current exact pack/manifest/payload digests and
version, installation state and highest accepted version+pack digest, with
at most one exact previous rollback record. Max 128 identities including
removed tombstones, max 256 retained artifact objects, max 128 MiB total
artifact bytes. This ensures storing signed uploads can't grow indefinitely
without explicit owner review. The catalogue is one authority, not a
second Android database. A missing catalogue in a nonempty root is not
silently reinitialized.

The trusted broker's exact approved intent includes before revision + state
digest, current installed pack digest and explicitly approved new pack
digest. It must separately confirm actor/scope/current grant/manifest
capability diff and user approval before this library is called. These
types are host-only domain data; a guest cannot mint an approval by passing
JSON to a store that it cannot reach. Installation/default update returns
**InstalledInactive/UpdatedInactive**, not active/running or granted
permissions. Disabled user intent survives upgrades. Even an inactive
record provides no invocation approval. The host must separately check the
current trust snapshot, actual supported ABI/entrypoint/ceilings/caps,
specific permission, scope/grant epoch, lease and readiness. No automatic
enable or OS registration. `read_verified` reopens exact object bytes,
cryptographic rechecks under current trust and consistent catalogue; the
result is bound to the locked catalogue and `reverify` rejects after
revision/state moves. Runtime must bind its own current approval/lease
before dispatch and ignore stale outputs.

Upgrade stages verified immutable objects, fsyncs/readbacks exact bytes,
then writes and fsyncs `catalog.next`, verifies exact canonical bytes,
atomically renames it over the catalog, fsyncs directory and reads exact
catalogue stamp back. Only then is an installation receipt issued. A
conflict, invalid signature, tamper, changed source or failed object stage
leaves prior catalogue authority untouched. A staged metadata failure is
uncertain, not success; caller must not blindly retry. Before rename, the
previous authoritative catalogue remains. If a complete unpublished
candidate is present after restart, reads/edits are blocked;
`pending_recovery` returns exact old/new digests and revision, and only
explicit reviewed `discard_unpublished` removes that metadata stage with
readback of unchanged authority. It never automatically commits/replays
the candidate. Invalid/partial/unknown pending files are held for
operator review rather than guessed; after rename without pending, exact
current catalogue stamp settles a known previous attempt. Tests simulate
abrupt real process exit before publication and after actual publication.

One explicit `rollback` can restore the exact retained immediately prior
version if still cryptographically trusted; it is an approved transaction
with catalogue CAS and exact current/previous digests, preserves Disabled,
consumes the rollback record and leaves the highest accepted version+pack
digest unchanged. It never automatically downgrades on failed runtime
admission; no arbitrary older version or changed equal-version bytes may
be reinstalled. Future runtime permission checks remain separate. Before
disabling, updating, rolling back or uninstalling, the trusted broker must
revoke/drain actual worker leases under its lifecycle authority. Store
receipts attest metadata changes, not worker termination. Reopening a
Disabled item is an explicit verified transition only to Inactive. Uninstall
removes installation authority and keeps version tombstone. Immutable
objects may remain for recovery, so removal receipt is not physical erase.
Explicit `purge_unreferenced` may remove exact independently reviewed
content-addressed bytes no current/rollback install references, with
fsync/readback; never delete unrelated or ambiguous paths. Retention and
purge policy should be surfaced to the operator. This candidate stores no
plugin credentials or source URLs.

## Tests and acceptance

In isolated optional host CI with Rust 1.100.1 and exact Cargo.lock:

```sh
cargo fmt --check --manifest-path platform/rust-plugin-package/Cargo.toml
cargo clippy --locked --all-targets --manifest-path platform/rust-plugin-package/Cargo.toml -- -D warnings
cargo test --locked --manifest-path platform/rust-plugin-package/Cargo.toml
cargo test --release --locked --manifest-path platform/rust-plugin-package/Cargo.toml
```

Public deterministic test fixtures prove actual Ed25519, raw manifest/payload
tamper rejection, canonical parsing and fixed framing, wrong signer/scope/
revocation, detached publisher/installer agreement, typed data-only pack,
real private Linux store/CAS/lock/reopen, staged corruption and symlink
refusal, stale re-verification, update and disabled preservation, approved
exact rollback/high-water checks, tombstone/purge/reinstall, and real
child process exits before metadata publication and after actual commit
without automatic replay. No plugin is executed, no devices/network
services started, no secret account/subscription data used. These are
standalone package/store tests, not a complete host control service,
Android/Windows/macOS integration, actual permission UI, or public release.

## Portable catalogue protocol and signed display-only data pack

The platform-neutral `CatalogModel` and `CatalogDraft` are the **same**
installation, upgrade, disabled, exact rollback/high-water, remove and
reopen transitions consumed by the Linux store above. No second installation
authority is introduced. The model encodes/decodes the *same exact* bounded
canonical catalogue JSON. A draft exposes before/after digests and proposed
operation, and the exact next metadata bytes. `compare_readback` returns
only BeforeBytes, AfterBytes or Unknown; it cannot issue a durable receipt,
claim filesystem ownership or prove worker retirement. The actual OS
adapter must own the one lock, verify current approval and source under the
host lease, stage/fsync exact signed artifacts, check the current stamp,
write the new bytes, confirm durable atomic publication and read back the
real file. No adapter can promote a synthetic model or copied bytes into
actual installation success. Uncertain effects are never automatically
replayed. Linux uses this shared planner through its actual entry points,
and tests compare the plan bytes and real file byte for byte.

Stable package identity includes signed manifest kind and ABI in addition to
source, signer key and plugin id. A new version of the same id cannot
transition between DataPack and CoreWasm or change ABI, even after
uninstall/tombstone; use a distinct reviewed identity for a different kind.
Actual upgrade re-verifies the current installed immutable signed artifact
before staging (a deliberately purged removed tombstone preserves its
prior durable verified kind and anti-rollback identity); all reads/reopen/
rollback verify signed kind/ABI against the actual catalogue. Local schema
1 lacked that proof and was never released to production users. It is
rejected without auto-rewriting, deleting or guessing kind from byte names;
preserve old/current/pending files for separately reviewed recovery. A
valid schema 2 pending stage still obeys exact before/after receipt rules.

The sole admitted typed `data_pack` payload format in this candidate is
a compact canonical JSON object in this exact order:

```json
{"schema_version":1,"kind":"service_catalog_presentation","entries":[{"service_id":"demo-chat","locale":"en","label":"Example Chat"},{"service_id":"demo-chat","locale":"zh-Hans","label":"示例聊天"}]}
```

The manifest remains unchanged: kind=data_pack, abi=data_v1, no
entrypoints/capabilities and zero execution ceilings. Payload at most
256 KiB, 1..1024 unique entries ordered lexically by service_id then
locale, finite locale enum en/zh-Hans/zh-Hant, canonical bounded lowercase
stable service IDs and short inert label text (at most 64 Unicode scalars,
192 UTF-8 bytes, no control/bidi/zero-width/markup punctuation). No URL or
executable fields, domains, rules, icon path, endpoint, credential, script,
HTML, navigation or arbitrary resource loader. Render the plain string as
non-clickable text, never linkify, treat as command, AI instruction or
security/permission message. Label validation is not a claim that a string
is an official brand or immune to visual similarity; source review and
trusted host approval remain necessary.

Signed package verification commits to the exact canonical payload;
installation/rollback/reopen additionally reject malformed or unrecognized
data shape (signed arbitrary bytes alone no longer suffice for an installed
data catalogue). `ApprovedNativeLabels` is explicitly provisioned by the trusted host
from the existing reviewed registry (bounded 4096 stable IDs and at most
three exact locale labels per ID, never derived from plugin text). Only
`VerifiedDataCatalog::decode` of currently verified immutable signed
bytes against that exact native-label registry produces a display-only
projection; an unknown service ID or missing exact locale rejects the whole
pack. `supplemental_label` returns an inseparable typed pairing of the
canonical native ID and primary label with signed pack digest and separately
marked supplementary text. The supplementary field excludes URL/path
punctuation (including dot, slash, colon, @); the renderer must not linkify
it. Unicode lookalikes cannot be reliably eliminated by string validation,
so the host must always retain native identity and primary canonical label,
display signed text as a distinct optional supplement, never as the primary
label or an identity, routing target or security prompt. The host keeps
the exact installed digest, current catalogue stamp, source trust,
native-label registry and presentation permission current and retires the
projection if any change. No new service,
domain equivalence, routing change or default activation occurs. A typed
data pack does not link or start any WASM engine, and the ordinary APK
still does not link this optional crate. The source format is independent
of operating system; no platform install capability is inferred from
successfully verifying a data signature or decoding label bytes.

### Future Windows/macOS adapter acceptance (not enabled)

- Windows: provision the service/user-specific private root with verified
  owner SID and explicit DACL/ACL; reject reparse points, path aliases,
  unexpected volume/mount and inherited write rights. Hold one OS-backed
  exclusive lock per catalogue. Require source/replacement/optional backup
  on one approved volume. Microsoft documents differing failure states of
  [ReplaceFileW](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-replacefilew)
  and separate [FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers);
  test exact readback and recovery instead of assuming that a generic
  rename is atomic/durable or weakening ACL checks. See
  [file security and access rights](https://learn.microsoft.com/en-us/windows/desktop/FileIO/file-security-and-access-rights).
  No administrator escalation solely for a data pack.
- macOS: use the real process's approved app/container
  [Application Support](https://developer.apple.com/documentation/foundation/url/applicationsupportdirectory)
  directory via platform provisioning. Honor actual App Sandbox and OS
  access; do not assume shell/home access. Verify ownership, no aliased
  paths/symlinks and filesystem durability semantics, lock and exact
  readback. Apple's [App Sandbox guidance](https://developer.apple.com/documentation/security/protecting-user-data-with-app-sandbox)
  and [disk writes guidance](https://developer.apple.com/documentation/xcode/reducing-disk-writes)
  distinguish storage access and best-effort persistence. Validate fsync/
  stronger supported flush where needed without promising protection
  against all power loss or adding background write churn.
- Test on actual OS/ABI: simultaneous owner attempts, permission revocation,
  unsafe ACL/symlink/reparse/mount, closed/open handle sharing conflicts,
  locked file, disk full, process termination before staging/after staging/
  after actual replace, current and previous version rollback, disabled
  state across restart/update, uninstall/purge exact readback and preservation
  of corrupt/ambiguous evidence without guessing. The portable model does
  not provide these OS-specific guarantees. Until such implementation and
  native test receipts exist, Windows/macOS/Android storage remains
  unavailable; no fallback to Linux or unsandboxed filesystem operations.

`filesystem_store_support()` explicitly reports Unsupported on non-Linux
targets; LinuxCandidate means compiled adapter, not side effects, installed
daemon or authorization. Actual Rust 1.100.1 `cargo check --locked --tests`
was run for x86_64-pc-windows-msvc, aarch64-pc-windows-msvc,
x86_64-apple-darwin and aarch64-apple-darwin; this verified compilation of
portable library and test source only, not linking or running on these OSes.
No native Windows/macOS store or permissions have been activated.

## Signed metadata for the optional manager

`VerifiedPluginPack::summary()` produces a bounded read-only
`VerifiedPackageSummary` with private fields and no public constructor or
Deserialize. It contains actual manifest id/kind/ABI/version, source and
signer id/key digest, pack/manifest/payload digests, exact required/optional
capabilities and sorted capability union, and full LXWP byte length. It
contains no payload, raw manifest, filename, filesystem path, URL or
credential. `PluginStore::inspect_verified` obtains this summary only
after verifying the current catalogue stamp, exact signature-backed
record/source/digest, and immutable bytes under current trust; permits
metadata inspection for both Inactive and Disabled without reopening or
returning an executable lease. `review_model` is an actual read of the
current canonical catalogue, not approval or a secondary authority.
`review_reopen` and `review_rollback` return the existing shared pure
draft plus actual signed metadata for host review only; no write, enable
or worker operation. The separate runtime-facing `read_verified` still
requires Inactive actual record and host execution permission.

## Optional offline publisher executable

This finite tool uses the existing canonical manifest and exact LXWP frame
helpers. It is independent of the runtime, installer, manager, APK, network
and publication service. Build the Linux CLI explicitly:

```sh
cargo build --locked --release --features offline-publisher --bin lxseek-plugin-publisher
```

The feature is off by default and adds no dependencies. The standalone
safe-file adapter is Linux-only; other platforms report unsupported until
their native atomic no-replace file/permission behavior is implemented and
tested. The underlying manifest/signature helpers remain portable.

Provide a canonical reviewed manifest, exact payload bytes, and the actual
source artifact whose SHA-256 is the signed `source_sha256` commitment. The
source artifact is hashed by bounded streaming (maximum 64 MiB) but never
extracted, parsed as a script, executed or uploaded. The payload and manifest
are bounded by the existing package contract. ABI, kind, entrypoints,
capabilities, version and license identifier syntax are validated by the
canonical contract; this does not validate a runtime or grant permission.
The source hash proves equality with the **specified source artifact**,
not reproducible compilation, source availability or redistribution rights.
Independently review actual provenance, the license and build procedure.

Every invocation explicitly supplies:

- Source/channel ID, independently confirmed publisher signer and plugin ID.
- Actual reviewed **Ed25519 public key**, 64 lowercase hexadecimal digits.
  There is no default key, key generation, private key import, discovery
  or trust on first use.
- SHA-256 of the exact canonical reviewed manifest bytes, lowercase hex.
  This binds the full review including version, ABI, source and payload
  hashes, license and capabilities. No normalizing/re-serializing the
  manifest silently.

The external source ID is the caller's reviewed trust-channel binding,
not an additional field signed into the LXWP manifest. The manifest
signature binds the signer ID; the actual independently reviewed key
verifies the detached signature and is included by fingerprint in the
receipt. The host has its own separate trust/enrollment policy and need
not accept a package produced by a publisher.

Set `P=lxseek-plugin-publisher`, and explicit reviewed `SOURCE`, `SIGNER`,
`ID`, `PUBLIC_KEY_HEX`, and `MANIFEST_SHA`. Use canonical absolute local
file paths and a separately prepared owner-only 0700 output directory.

```sh
"$P" --source "$SOURCE" --signer "$SIGNER" --id "$ID" \
  --public-key "$PUBLIC_KEY_HEX" --manifest-sha256 "$MANIFEST_SHA" \
  prepare /absolute/manifest.json /absolute/payload.bin /absolute/source.tar \
  /absolute/private-output/signing-message.bin
```

This writes the existing domain-separated signature message verbatim
and prints its SHA-256 receipt. `signature_verified:false` is intentional.
Perform signing only in a separately authorized, protected signing
environment. Do **not** give this CLI a private key. Return exactly 64 raw
detached Ed25519 signature bytes in a local file (not PEM, Base64, or text
hex).

```sh
"$P" --source "$SOURCE" --signer "$SIGNER" --id "$ID" \
  --public-key "$PUBLIC_KEY_HEX" --manifest-sha256 "$MANIFEST_SHA" \
  assemble /absolute/manifest.json /absolute/payload.bin /absolute/source.tar \
  /absolute/detached-signature.bin /absolute/private-output/plugin.lxwp

"$P" --source "$SOURCE" --signer "$SIGNER" --id "$ID" \
  --public-key "$PUBLIC_KEY_HEX" --manifest-sha256 "$MANIFEST_SHA" \
  verify /absolute/private-output/plugin.lxwp /absolute/source.tar
```

Assembly calls `assemble_verified` and the actual trust verifier over the
exact output frame, checking its key and reviewed manifest again. Identical
inputs/signature yield identical LXWP bytes. Verify independently checks
the actual package file, exact signed manifest/payload and source artifact
without writing anything. Receipts include source/signer fingerprints,
manifest, source, payload and output SHA-256, version, ABI, kind, license
identifier and byte lengths; stdout contains no raw payload or key.
`published:false` and `execution_verified:false` always: neither cryptographic
validity nor the declared ABI proves a working plugin, installed permission,
host data catalogue compatibility, legal approval or publication.

The process requires an unprivileged ordinary local owner, never root or
setuid. Inputs must be owned canonical regular single-link files with no
unsafe ancestor or other-writable permissions. Devices, FIFOs, aliases,
oversized or concurrently inconsistent inputs are rejected. Output requires
a canonical private directory and an explicit safe basename. It uses one
exclusive private staging file, fsync, exact byte readback, anchored
Linux `renameat2(RENAME_NOREPLACE)`, directory fsync and final exact
readback. It then verifies the caller-visible parent directory device/inode
(and canonical path) and destination file identity/metadata against the
anchored readback. An observed directory move or target replacement,
even with identical bytes at the new path, returns uncertain and preserves
both files. This is a point-in-time check, not a promise against later
filesystem mutations by the same UID. If the platform cannot provide atomic no-replace, it fails rather
than using overwrite/cross-device fallback. Existing files, including
symlinks, are never replaced; no output appears for rejected semantic,
hash or signature checks. A crash may leave only this invocation's
uniquely named private staging artifact, which is not automatically
promoted. The same-UID trust boundary is not a sandbox against another
malicious same-user/root process.

Exit status: **0** exact prepared/assembled/verified receipt; **2** invalid
or out-of-bounds input; **3** verification rejected; **4** local operation
unavailable; **5** destination exists untouched; **6** write/receipt
uncertain after visibility. On 6, inspect/verify the actual existing file
before doing anything else; never overwrite it or blindly retry. No
automatic signing, trust enrollment, install, network or release operation
follows this CLI.

Actual executable tests use only a deliberate public fixture signing key
and synthetic local data pack/source, including independent prepare/sign
(outside the tool)/assemble/verify, deterministic bytes, invalid
signature/payload/source/manifest, no-overwrite concurrent child processes,
symlink/hardlink and length/permission failures:

```sh
cargo test --locked --features offline-publisher
cargo test --locked --release --features offline-publisher
```
