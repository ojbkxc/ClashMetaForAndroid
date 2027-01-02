# Android module domain bridge contract tests

Development-only integration crate for the actual `android-module-control`,
`rust-control` and `rust-module-lifecycle` domain crates. It adds no production
host, listener, journal or dependencies outside those
existing crates. Run after both module-domain crates are present:

```
cargo test --manifest-path platform/android-module-bridge-tests/Cargo.toml --locked
```

The test fixture deliberately has a **single** authoritative `Lifecycle`, and
a simulated image of its durable `Intent`. All grants, confirmations, child
identities, manager observations and validation/ready/cleanup receipts are
synthetic inputs, not Android observations. An in-memory record list exercises
the required host transaction ordering, not durable storage or its crash safety.

## Contract verified across both domain crates

- A wire admission and authoritative lifecycle command are neither a completed
  execution nor a Ready/Stopped receipt. Only same-owner actual lifecycle
  readback may project Ready, and stop remains pending until cleanup settles.
- Current observed lifecycle owner plus exact selected profile revision,
  generation, state version and durable intent revision fence admission.
  The synthetic unique owner nonce stands in for the real host's collision-
  resistant full boot/nonce/serial owner projection; production must implement
  and validate that mapping. Generation derives from committed start revision
  within that owner, not from an independent process identity.
- Recheck grant and explicit confirmation under the lifecycle lock; journal
  exact intent CAS, approval consumption and idempotency as one transaction
  before effect admission. Exact retry can return prior **intent** receipt, not
  a second launch or a fabricated Ready receipt. Conflicting key/reused
  approval/retired owner/revoked grant are denied.
- Failed start persistence must not launch; failed stop persistence invokes
  safety cleanup but remains unknown until durable stop is actually committed.
  Unexpected restart cannot ignore unresolved stop durability.
- Manager disable/remove independently fences old work. Re-enable after
  unknown/disabled is blocked until durable manager intent is updated; no
  automatic start. Start in the generic wire contract always defaults
  resume-on-boot off. Any boot opt-in needs a separate local confirmation.
- Late launch settlement, foreign child, failed/retired readiness and rollback
  preserve ownership. A failed start may require explicit stop and then start
  again in the current conservative admission contract.
- Offline validation is advertised only when the trusted platform actually
  provides it; exact profile/authorization scope is checked again before use.
  Foreign ownership is not Ready for this module.

A future real host must separately prove secure authenticated local transport,
immutable profile-to-config binding, durable transactions (including process
death, failed writes, effect admission and restart fencing), truthful manager
and resource observation, platform privilege checks, strict owner identity and
actual readiness/cleanup. A fixture PASS is not proof of any of these platform
operations or of an installed/working Magisk module.

## Linux native child fixture

The separate Linux regression launches a real fixture child for two generations,
validates its actual process identity and private pipe challenge, and checks
bounded graceful EOF cleanup and stale-ticket rejection. The journal and
manager observations are still synthetic. This exercises OS process ownership,
not Android, root, Magisk/KernelSU management, packet readiness or a flashable ZIP.
