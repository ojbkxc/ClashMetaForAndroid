# Desktop native traffic history: scope and rollout contract

Status: candidate, **not a production history endpoint**. The current shared
desktop Web/GUI live traffic view is unchanged. Normalized desktop runtime
configuration explicitly disables Meow's persistent ledger until the
per-profile opt-in/startup/owner integration is verified. Advanced native YAML
fallback is preserved as before: its original persistence behavior is not
attested and it must not expose the new history feature.

## Native data and privacy

Pinned Meow v0.34.1, commit `5ace53975cb654b8d26b7359bbe7390cb2c7ef61`,
provides `GET|DELETE /traffic/ledger` in its full build. The native ledger
writes payload bytes/connections by local day, registrable domain or bare IP,
application (where the platform can actually identify it), leaf outbound and
optional dialer carrier, and interface label. It has no profile ID. By default
the standalone full core may enable that ledger when a controller is present.

- The legacy desktop `core-work/traffic` may contain mixed subscriptions.
  Do not read, migrate, rename, merge or delete it through the new feature.
- A future user-selected profile option may enable only site and leaf-outbound
  recording in its own `profile-runtime-v1/<profile-id>` home. Default off.
  Render `traffic-ledger: {enable: true, hosts: true, apps: false}` explicitly
  only when a private home is verified. Opt-out renders all three false.
  Do not infer an application from a hostname, proxy name or OS guess.
- The native ledger owns one SQLite database and its existing 60-second
  flush, plus stop/close/day-boundary settlement. No second database, no UI
  polling or packet-path instrumentation. The pinned implementation prunes
  to 62 days **on flush** (covers last month); stopped/disabled profiles may
  retain previous files until an explicit clear or a subsequent native prune.
  The allowed UI queries are today, current month to today, and last month
  only. The pinned standalone core defaults to UTC without a verified
  embedder time-zone update; label UTC until the OS adapter is implemented.
- A policy row can include a dialer carrier hop. Subtract its native
  `via_upload`, `via_download`, and `via_requests` to derive primary
  leaf-outbound counts. Keep historical labels (including DIRECT/REJECT
  and unknown labels) rather than attributing them to a current renamed
  node. A disabled or failed receipt is not zero history.

## Host admission and clear

The Unix candidate verifies non-other-writable data root, private 0700
profile collection/home/traffic directory, exact profile marker (0600,
random storage identity), regular owner-controlled SQLite entries with no
symlink or hardlink, and bounded read size. A pre-existing unmarked or
mismatched home is never adopted. It does not claim protection from a
compromised same-UID process. Windows history admission remains unavailable
until native ACL/reparse ownership acceptance is implemented; normal proxy
behavior is unaffected.

The actual runtime integration must use the selected `ProfileMeta.id` and
explicit per-profile setting. Use the identical verified home for offline
`-t -d` and the live child. Stage required Geo files in that home without
sharing mutable caches or copying the legacy traffic directory. If the
isolated plan cannot validate, keep the ordinary normalized proxy path with
ledger explicitly off rather than sacrificing connectivity for statistics.
Raw YAML provider paths may depend on the existing shared core workdir;
its parser-safe persistence override needs separate compatibility validation.

After the existing CoreSupervisor owner is control-verified, capture exact
PID, port, random secret, history mode and assigned home in its in-memory
receipt. Revoke it with existing owner retirement and compare before and
after an explicitly requested authenticated read. No browser/UI value
can manufacture the receipt. Never expose controller secrets or file
paths in UI. No API routes for this contract are added by this candidate.

Clear only after an explicit user confirmation for the exact selected
profile/owner/home and while holding the actual service transition guard.
Use authenticated native `DELETE /traffic/ledger`, require its 204
receipt and unchanged owner. No automatic clear on opt-out, stop, refresh
or subscription change, and no writes to subscription quota/metadata.
Offline/stopped-owner removal and native filesystem/SQLite verification
remain separate acceptance items; do not improvise by unlinking a database.
