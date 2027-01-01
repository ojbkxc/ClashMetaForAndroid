# Android-priority partial release model (offline only)

If a desktop build is stuck, Android 200050 can be independently staged
without modifying a desktop release asset. The original entire-generation
21-file Plan and journal remain strict and retain their existing digest
schema. A separate AndroidPartialPlan type has its own digest, exact scope,
signed pair receipt SHA and signing preflight SHA, retained desktop source,
and independently verified preserved v2.0.3 backup inventory.

The planner checks the complete exact current combined release and 200049
updater marker, backed-up current 21 and v2.0.3 four canonical bytes, strict
historical signer/ABI and both exact new signed/unsigned Go and pure Rust
200050 APKs using existing validators. It checks the retained six desktop
archives against their original source/manifests. Before calling this offline
planner, an operator must authenticate the actual combined sign-only run,
staged APK ZIP and backup ZIP receipts, and both unsigned source artifacts
using independently collected GitHub metadata. No local boolean, receipt or
digest is itself authorization to publish.

The Android-only plan's complete candidate inventory retains every desktop
row and its exact digest (including SHA256SUMS.txt); the shared Lease and
durable Journal can generate actions only for the four canonical Android
names and release metadata/tag. Desktop identities (IDs, names, digest,
size, status, canonical URL) remain immutable at every step. Old and new
Go updater markers are single, exact and increasing; no Rust automatic
update marker is added. Release notes explicitly distinguish current
Android source from retained desktop source and state desktop was not
rebuilt. The final public tag/source corresponds to Android only.

Both API-ID and canonical-public measurements of all 21 are required before
the offline lease can finish. Partial or complete rollback restores backed-up
old Android bytes and metadata/tag, deletes only this lease's confirmed owned
new Android IDs; desktop IDs are never touched. A lost receipt or foreign
change refuses automatic writes. Recovery still requires intact backup21 and
preserved v2.0.3 four bytes. The shared journal refuses unresolved durable
intents rather than guessing which remote write occurred.

No live transport, executable release CLI or publication workflow is
provided. Public replacement would be non-atomic and may expose mixed or
missing assets; this limitation must be addressed in any separately reviewed
live publication design. v2.0.3 is preserved, not deleted. No current
production release gate is widened.
