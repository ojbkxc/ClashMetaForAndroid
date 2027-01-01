# Android one-operation candidate (not installed or dispatched)

This controller exposes prepare-intent, execute-one and verify-receipt.
A separate reviewed manual Actions workflow must supply exact approved
canonical read-only review SHA, model plan SHA, product source, exact current
controller SHA and independently reviewed release-only binary diff SHA.
The controller verifies the product is an ancestor and the exact changed
paths are in a fixed release-only allowlist. The product source can remain
the signed cfc build while the controller has only approved release tooling.
No false claim that newly added controller files were included in the APK.

One distinct workflow run/attempt=1 per operation. Initial run number 1 has
no predecessor. Any later operation must use the immediately preceding run's
immutable receipt artifact ID/ZIP digest, verify exact controller/repository/
attempt/status and completed prepare, execute, and receipt verification
jobs. A skipped, failed, unknown, retried or intervening run blocks the chain.
There is no automatic retry/reset, even if apparently unchanged remote state.
A separately reviewed administrative reconciliation would be required.

Prepare: independently authenticate exact approved combined sign-only staged
pair and retained backup, both actual unsigned source artifacts, validate
historical signer and signed 200050 package, reconstruct scoped Android-only
plan and match independent review and plan SHA. Fresh current exact lease,
all old bytes on initial run, replay previous external journal on later run.
Append fsynced one-operation intent; emit only journal.ndjson and transition.json.
No remote mutation. The workflow must upload that immutable artifact and
independently obtain its exact ID/ZIP SHA from the provider before execute.

Execute: explicit manual execute confirmation, exact current workflow and
attempt, own completed prepare job and successful intent artifact upload,
exact externally downloaded intent ZIP and hash-chain prefix, current exact
lease. Local exclusive marker prevents same-job repeat; previous external
chain prevents next-run replay. For checksum upload verify corresponding APK
ID and independent actual API/public bytes first; before tag and final Go
marker independently verify all21. Exactly one bounded Android role
delete/upload or approved tag/metadata action through existing GitHub
transport helpers; no new credentials. No retry of mutation. Exact API
response and complete observed after-state, independent API/public byte
readback (including absence of deleted canonical role and all preserved
bytes), then emit journal receipt. The workflow must upload that immutable
receipt and independently verify its ID/ZIP SHA before the next operation.
Final completion only when full 21 matches target. Any exception or unknown
post-write readback leaves unresolved durable intent and no success receipt;
never infer outcome or retry. Explicit rollback can be prepared only after
a fully known externally verified previous receipt, using existing owned-ID
rollback model and exact backups.

Verify: independent runner downloads own immutable receipt and exact intent
again, verifies prefix extension and exact current lease, remeasures API and
public bytes and emits verified result. Terminal public result is not
claimed until verification succeeds. No live delivery has been run here.
GitHub lacks true atomic multi-asset CAS and narrowly scoped asset write
tokens. The external immutable artifacts replace an ephemeral local journal
as the chain of custody, not an atomic transaction or blanket permission.
The user accepts a brief interruption, but not unknown destructive retries.

The separate read-only review command supports product/controller SHA
separation (existing sign-only source gate remains strict by default).
A real operator must obtain and independently approve the canonical review
artifact from that workflow before executing. No workflow/dispatch or actual
remote writes are included in this candidate.
