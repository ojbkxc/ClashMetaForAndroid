# Android partial administrator read-only staging (not publication)

The user-approved Android-only scope and transient download interruption do
not solve the outstanding external-durability or authorization problem.

This candidate offers only the read-only administrator preparation command:
verified current v2.0.4 200049 exact combined21 and preserved v2.0.3 identity,
actual same-source combined sign-only run/attempt with required steps, two
independently pinned artifact ZIP IDs+SHA (staged signed pair, retained
backup), two original unsigned source proof strings, exact signed 200050
validation and retained desktop archive source checks. It re-downloads API-ID
and public canonical old21 and preserved4 to compare against the retained
backup and current lease. It emits a canonical plan/review digest with exact
four Android mutable names, immutable desktop17 identities, signed/backup
proofs and source receipts. It never signs, invokes write API methods,
dispatches workflows, installs or publishes.

The optional expected plan SHA is an independent review input, not permission
to execute. An administrative approval interface must bind both the exact
reviewed model-plan digest and the canonical review digest, which includes
the two independently retained artifact proofs and old-generation lease.
Even perfectly matching approval fails with
EXTERNAL_DURABLE_INTENT_RECEIPT_STORE_UNAVAILABLE. There is intentionally
no executor.

The repository's existing journal is owner-private runner-local fsync. An
Actions artifact uploaded at job completion is not an independently durable
acknowledgment before and after every write. There is presently no verified
external journal store with authenticated append-only compare-and-swap,
independent exact byte/hash readback and acknowledged durable intent/receipt
records. GitHub token contents:write is not limited to the four asset IDs,
GitHub has no multi-asset atomic transaction or per-operation conditional
delete/upload CAS, and competing external changes cannot be canceled by our
Actions concurrency group. Do not substitute browser uploads, ad-hoc API
calls, local-only ephemeral journal or blindly retry uncertain outcomes.

Before a separately reviewed execution capability can be considered, it must
verify an externally retained backup with stable receipt/hash; external
journal intent and current state hash durably acknowledged before every
single mutating operation; live exact identity check immediately before
that operation; exact response receipt and independently measured API/public
bytes after, externally durable receipt before proceeding; uncertain result
stops with unresolved record, known failure only exact owned Android rollback;
all21 readback before tag and before last Go marker, all21 after;
preserved old version remains untouched. Approval to tolerate brief missing
downloads does not authorize weakening these requirements.

The read-only adapter cannot be converted to a writer via an option; write
authorization and administration permissions remain separate. All tests use
local fake API responses and no credentials/network.
