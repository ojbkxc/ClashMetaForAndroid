# Combined release signing staging (candidate, not publication)

The current stable release contains exactly 21 public files. Existing four-file
sign/publish and add-only controllers are not valid for it and remain unchanged.
The new manual combined sign-only workflow uses only contents:read/actions:read
and the same android-stable-release concurrency group. It never uploads,
deletes, patches or retags public assets.

Inputs: explicit old stable release ID, its tag source commit and old Go updater
versionCode, and independently verified exact Go and pure-Rust source run,
artifact ID and inner APK SHA256. New source must be current main, same
versionName/tag, and strictly higher versionCode. The default confirm-sign=false
runs only preflight; confirm-sign=true runs a separate signer job after it.

Before using signing secrets, preflight checks the exact complete 21 identities
and current Latest/tag, the unchanged v2.0.3 release/tag, reads both API-ID
bytes and canonical public URLs, verifies actual bytes and sidecars including
desktop index, and verifies historical Go/Rust signing identities and ARM64
package/version in the backups. It then independently retrieves exact same-
source successful unsigned Go/Rust artifacts and runs their existing verifier.
The backup artifact contains only public previous bytes and preflight receipt.
The signer runner repeats those checks without signing secrets and requires
the canonical preflight proof to match the first job.

Signing uses the established exact four-file sign/zipalign/verify_signed
implementation (shared by a non-relaxing extraction from the existing
controller). It checks the current combined lease again immediately before
and after signature verification. The result has a distinct operation and
artifact name, public_release=false and release_eligible=false. The historical
dual-tag publish workflow cannot accept this different workflow receipt.
No combined publication adapter or recovery transport is implemented.

The signer is a staging capability only. A future reviewed combined replacement
requires authenticated six-desktop artifact manifests, reviewed complete
21-file source plan, durable backup/intent and exact rollback semantics.
The current release is never modified by this workflow.
