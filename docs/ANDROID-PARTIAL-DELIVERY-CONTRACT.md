# Test-only Android priority delivery integration contract

No production API adapter or workflow is implemented. The integration driver
exists only in test_android_partial_delivery_contract.py and accepts exactly
the local in-memory FakePort. This is a simulation for review, not a way to
mutate GitHub.

An eventual separately reviewed approval must bind exact current stable
release ID, tag SHA, Latest ID, full immutable 21 asset identities, preserved
v2.0.3 identity and backup; authenticated successful sign-only run/attempt and
pair+backup artifact IDs/ZIP SHA, unsigned source run/artifact IDs and inner
APK SHA, historical signer/200050 package verification; AndroidPartialPlan
digest, four allowed mutable names, retained desktop 17 IDs/digests/source,
new Android source/200050 and prior 200049, canonical reviewed release body.
Explicit Android-only authorization must not imply desktop or older-release
deletion. Preflight alone never authorizes publication.

The fake driver checks old API-ID/public canonical all21 and preserved backup
bytes before starting, privately stages exact four approved candidate files,
then uses the shared owner-private fsynced Journal. One exact intent is
persisted before every simulated write; full current identity is re-read
immediately before operation, delete matches the exact owned ID and upload
matches approved staged bytes. New receipt and complete after-state are
verified and journaled before proceeding.

Forward order is specifically:
1. Rust manual checksum removed, Rust manual APK old ID removed, new APK
   uploaded, its exact ID+actual API/public bytes checked, checksum restored.
2. Go checksum removed BEFORE old canonical APK removal; upload new Go APK,
   check exact new ID+actual API/public bytes, only then restore Go checksum.
3. Independently measure all21 API-ID and public canonical bytes with old
   200049 updater marker still intact.
4. Move tag, recheck all21 and preserved bytes, only then publish final metadata
   with 200050 Go marker LAST. Final readback must independently match all21.
   The existing all-21 generation plan ordering is unchanged.

Definite synchronous no-write failure is recoverable only under exact
unchanged lease. Unknown transport outcome, lost receipt, foreign identity or
crash with unresolved durable intent must not be guessed or silently retried.
Known rollback hides Go checksum first if Go pair changed, restores old Go APK
and checksum and other original Android bytes, tag and exact original
metadata marker last, verifying bytes before each checksum/tag/marker and all
21 again at completion. Only confirmed owned newly added Android IDs may be
deleted; restored originals may have new IDs, desktop 17 retain exact IDs.

GitHub lacks atomic multi-asset replacement, asset-scoped write token and
cross-asset compare-and-swap. The common lock serializes cooperating
workflows, not human/external changes. Old marker and checksum-last ordering
reduce unsafe updater prompts/downloads but cannot eliminate the transient
mixed/missing interval: existing Go updater independently checks checksum and
exact build code, so inconsistent responses should be refused; no always-
available guarantee follows. A production transport needs a separate safety
review and explicit approval of these limitations. Do not use manual uploads
or older-release deletion as a workaround.
