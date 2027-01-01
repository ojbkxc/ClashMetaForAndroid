# Native browser viewer: signed candidate review and future host lifecycle

Status: independent offline **test/review** candidate. No production trust
root, signature material, release, installer, process launch, real website,
browser extension execution or platform permission is added. Base APK,
proxy service, desktop management WebView and existing .lxwp/Wasmi host
remain untouched.

The manual viewer build workflow creates unsigned native candidate zip
with version, exact compiler/source/target, binary headers/digests and
manifest flags. At this stage those artifacts are not production native
applications and their actual Wry runtime/navigation/storage/network
behavior isn't established by native compilation. Do not relabel them
release eligible after attaching any cryptographic signature.

## Separate detached candidate-review envelope

`tools/browser_viewer_signed_review.py` is optional offline author/reviewer
tooling, not installed runtime. It accepts exact archive bytes and
independently reviewed target/version/source/archive SHA/reviewer-key
digest. Uses existing header verifier and exact candidate ZIP shape:
seven fixed members (two binaries, README, LICENSE, NOTICE, Cargo.lock,
candidate-manifest), bounded compressed/uncompressed sizes, actual entry
mode, uniqueness, no zip traversal/extraction or symlinks, exact member
readback and binary digest/architecture, fixed reviewed lock pin, precise
manifest identity/flags. Embedded evidence digests are metadata, not
independent proof of native runtime. The actual archive SHA commits to
all member contents. No inferred trust from filename, self-reported
candidate manifest or signature. No arbitrary path or external URL.

Explicit external reviewer may sign the returned canonical ASCII/UTF-8
JSON bytes with separate domain `lxseek-native-browser-viewer-candidate-review-v1\0`.
The helper never creates or reads a private key. Verification redoes
signature and complete exact candidate checks against the supplied
externally reviewed Ed25519 public key digest; a missing crypto provider,
wrong key/bytes/identity/shape or changed candidate fails closed. The
optional Python test tool uses cryptography 50.0.0; it does not provision,
screen or rotate production roots or implement a native approved publisher
key store. A real release trust registry needs separate weak-key rejection,
revocation, anti-rollback and durable native owner authority. Signing the
candidate review with any key **cannot** set execution_authorized or
release_eligible true, and cannot be fed to signed .lxwp ABI or Android
companion release schema.

CandidateReviewSession is a transient native-host-side presentation model
for explicit local review. Only verified candidate metadata can appear;
clear it before every recheck, retire on owner/session/trust epoch change
or explicit close. No launch action or permission exists. An actual UI must
obtain current scope/trust/bytes independently from its authoritative local
native owner; this pure model cannot establish that authority or provide
trusted runtime evidence. Do not expose its Python objects to guest,
renderer or AIGX.

## Future standalone host lifecycle (not implemented)

1. Candidate signature is just evidence of external review of exact bytes,
   not OS code signing, notarization or authorization. Before official
   distribution, independent native runtime/permission/storage tests
   must produce a separately reviewed versioned **release** record with
   selected target, publisher identity, OS signature, exact hashes,
   actual native acceptance scope and explicit revocation/high-water
   policy; never mutate or promote this candidate record.
2. User explicitly chooses a native package and scope. A future native
   manager verifies trust and exact bytes before safe private staging,
   rejects unexpected paths/files, and verifies installed immutable slot
   bytes and OS signatures again. No install, download, activation or
   autostart exists in this tooling.
3. For first launch qualification, permit only the exact inert-preview
   binary and fixed `--show-local-preview` argument after local human
   confirmation and actual current installed readback. Keep the origin
   viewer executable unavailable in this policy (it stays an independently
   discussed native candidate). No external-navigation activation, no raw
   argv/URL/env, inherited credentials or management bridge. Existing
   reviewed WASM business proposals remain in a distinct optional owner/
   signed package boundary, not a webpage or native viewer runtime.
4. A real native process owner must bind exact installed identifier, trust
   epoch, native process/handle identity and foreground grant; report
   Running only after verified actual launch, observe/retire on close,
   redirect cancellation or crash, and distinguish uncertain drain
   from stopped. Do not remove/update a slot until proved idle/drained;
   unknown cleanup blocks action. No OS process management is implemented
   today. Neither a signature nor this review projection attests install,
   startup, process readiness or actual navigation/cleanup.
5. Uninstall/revocation/disabled tool never alters core proxy configuration
   or traffic. No base runtime, permission transfer, shell/Root, default
   background activity, identity simulation or proxy-scope claims.

## Local verification

Use a reviewed independent offline test environment with the declared
optional Python crypto dependency, not the base application environment.

```sh
python3 -B -m unittest discover -s tools -p test_browser_viewer_signed_review.py
```

Five tests use fresh ephemeral Ed25519 keys and synthetic in-memory
ELF-shaped ZIP bytes only: actual signature and archive association, wrong
key/signature/archive, valid signature over attempted candidate promotion
or wrong scope, malformed archive/flags/architecture, and transient
projection/retirement. No real artifact download, OS trust, executable
launch or production signature is performed. The fixture temporarily
substitutes a synthetic lock pin only inside the test; the tool's reviewed
production candidate lock pin remains unchanged. Current actual build
run and its separately reported artifact hashes are independent evidence.
