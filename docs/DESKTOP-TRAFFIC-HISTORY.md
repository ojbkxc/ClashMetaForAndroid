# Desktop native traffic history: scope and rollout contract

Status: native startup and preference candidate, **not a production history
read/clear UI endpoint**. The current shared desktop Web/GUI live traffic
view is unchanged. Normalized configuration defaults to ledger off. The
authenticated history-preference management method persists an explicit
per-profile request while the core is stopped; a successful response means
the choice was saved for the next startup, not that any recording has
started. Advanced native YAML fallback does not expose per-profile history. A
parser-verified runtime-only override may explicitly turn native persistence
off; if that override cannot be established, keep the previous fallback
unchanged and do not attest that its original persistence is off.

## Native data and privacy

Pinned Meow v0.34.1, commit `5ace53975cb654b8d26b7359bbe7390cb2c7ef61`,
provides `GET|DELETE /traffic/ledger` in its full build. The native ledger
writes payload bytes/connections by local day, registrable domain or bare IP,
application (where the platform can actually identify it), leaf outbound and
optional dialer carrier, and interface label. It has no profile ID. By default
the standalone full core may enable that ledger when a controller is present.

- The legacy desktop `core-work/traffic` may contain mixed subscriptions.
  Do not read, migrate, rename, merge or delete it through the new feature.
- An explicitly enabled profile option may enable only site and leaf-outbound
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

The startup candidate uses the selected `ProfileMeta.id` and explicit
per-profile setting. It uses the identical verified home for offline
`-t -d` and the live child, writes the runtime config privately, and stages
required Geo files in that home without copying the legacy traffic directory.
If optional isolation preparation/validation fails, it falls back once
before live spawn to ordinary normalized proxy with ledger explicitly off.
It does not retry after an unconfirmed live process spawn.
Raw YAML provider paths may depend on the existing shared core workdir;
For a single ordinary block mapping with unique decoded root keys and no
root merge, a bounded event parser can replace or insert the exact
traffic-ledger entry. It then reparses the edited text and requires all
non-ledger events (including ordering and anchors) to match. Ambiguous
documents are not changed; their persistence remains unverified. The pinned
native acceptance test must confirm `enabled:false` and an untouched
synthetic old shared database before claiming off for a supported fallback.

After the existing CoreSupervisor owner is control-verified, the candidate
captures exact PID, port, random secret, history mode and assigned home in
its in-memory receipt, rechecks ownership, and revokes it with existing
owner retirement. No browser/UI value can manufacture that receipt.
Never expose controller secrets or file paths in UI. The preference
endpoint is not a data endpoint; read/clear remain private until the UI
binds them to the current profile and service transition guard.

Clear only after an explicit user confirmation for the exact selected
profile/owner/home and while holding the actual service transition guard.
Use authenticated native `DELETE /traffic/ledger`, require its 204
receipt and unchanged owner. No automatic clear on opt-out, stop, refresh
or subscription change, and no writes to subscription quota/metadata.
Offline/stopped-owner removal and native filesystem/SQLite verification
remain separate acceptance items; do not improvise by unlinking a database.

## Native acceptance fixture

Run the opt-in native test using a verified pinned Linux Meow executable:

```sh
LXSEEK_REAL_MEOW_TEST_BIN=/path/to/verified/meow cargo test --no-default-features \\
  --manifest-path platform/rust-desktop-app/Cargo.toml \\
  core::tests::profile_ledger_pinned_native_loopback_isolation_and_authorized_clear -- --ignored --exact
```

The fixture binds only loopback HTTP CONNECT and HTTP origin listeners, with
explicit local hosts and no OS proxy/TUN changes. It exercises the real
validation/start, true transported bytes attributed to independent synthetic
profiles, site and leaf-outbound ledger reads, disabled/unowned application
view, opt-out, restart, explicit clear, and an unchanged legacy sentinel.
It is separate from the ordinary synthetic preflight-failure fallback test.
