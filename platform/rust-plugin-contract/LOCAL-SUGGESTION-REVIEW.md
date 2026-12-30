# Optional native local suggestion review

The existing guest v1 `decode_draft` returns only `PlanRequest`, and the
optional AIGX connector's future verified HTTPS handoff stays sealed and
unavailable. Neither is a native approval. This incremental host library
adds a real reusable, in-process handoff to the **existing** native control
plan method for an explicitly imported untrusted suggestion. It is not
a new control authority, AI runtime, plugin executor, AIGX account flow,
public API, IPC/network endpoint, background automation or product UI.

The `local-review` Cargo feature is opt-in, adds no dependencies, and is
not enabled by the base package/runtime. Its input is the current native
v1 `RequestEnvelope` with the sole allowed method **Plan**; normal native
decoder enforces the existing 8 KiB cap, strict nested fields and version.
Any other method (including Apply/Verify/Undo) is rejected; unknown actions
and fields or incomplete/oversized data are never accepted. Only existing
SetMode and SelectTarget types are possible. Site/app/route edits, commands,
URL/credential fields, process control and direct network actions are not
supported. Raw AIGX fixture advice and rank hints cannot be consumed as plans.
There is no way to mint a verified AIGX request or plugin execution receipt.

## Host-owned review

1. Under the trusted host's existing single native control authority and
   local operator authorization, capture `LocalSuggestionReview` before
   fetching/receiving a suggestion. Actual native `read_status` checks
   current grant, owner and profile; non-Ready, pending writes, and missing
   plan permission/capability fail closed. Scope includes the exact
   generation/profile revision/state version and complete current grant.
   TTL is at most 30 seconds, clipped to the grant's own expiry.
2. Only the trusted local host may import an explicitly requested **untrusted**
   proposal. It builds the existing native envelope from a typed proposal,
   retaining the captured native token locally. Do not provide native tokens,
   grants, approval IDs, private node data or other state to an AI merely to
   create that envelope. Already decoded plugin suggestions may be manually
   imported this way, but this does **not** prove their signature, activation,
   invocation or AIGX connection. Never automatically transfer a synthetic
   connector reply or worker result to this adapter. No guest runtime or
   network handler calls it.
3. Consume the exact capture to obtain `LocalReviewedSuggestion` containing
   only the requested finite operation. For successful review, actual native
   readback must still match all captured values and the actual live grant
   must exactly match. Reject stale, expired, revoked, unknown, wrong scope,
   unsupported or malformed requests. No native plan/effect is created.
4. On the owner's separate explicit request for exact native impact preview,
   consume the reviewed suggestion to call existing `ControlState::plan`
   with the latest actual native grant/readback, trusted host-minted plan ID
   and monotonic time. This reuses native current target membership, actual
   before-value/no-change validation, permission and capacity checks. Result
   is the real native `Plan`: current and proposed values, impact and native
   expiry. A named label or unproved target cannot replace the exact real
   selector/target identities checked by the native control model.
5. Existing platform UI must display that **exact** native plan, get a
   separate owner approval (host-minted approval ID), and use existing native
   CAS/apply/idempotency and actual adapter verification. The suggestion
   adapter exposes no approve/apply/dispatch/verification capability. The
   native plan's independent expiry/authorization and receipt remain
   authoritative. No automatic retry, background prompt or effect.

Both review stages are consuming, non-Clone/non-wire objects. Dropping
them or any failed check gives no permission or native plan. The caller
must obtain the actual native state/grant from the one live host authority
under its existing admission lock; a copied Rust data model or synthetic
Ready is not a live system, and the library does not authenticate a second
state authority. A trusted platform adapter must separately revoke grants
and bind profile/node identities/readback. Tests use synthetic native
observations, including issued native dispatches, synthetic exact readback
and unapproved extra-change conflicts, but no executed engine effect, so
there is no claim of actual OS/router state, real UI approval, AI account
connection or production route mutation.
