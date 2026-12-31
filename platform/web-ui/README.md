# Shared WebUI — isolated P0 frontend candidate

One dependency-free static UI for future Linux headless services, desktop
thin shells, and Android Magisk host adapters. This is not a daemon,
Magisk module, Android APK, release or production controller. Both existing
Android engine APKs are untouched.

The visual tokens follow [UI-DESIGN-SYSTEM](../../docs/UI-DESIGN-SYSTEM.md)
and the [three-layer Android/Magisk design](../../docs/ANDROID-MAGISK-UX-AND-CONTROL.md):
neutral light/dark surfaces, 16–20px page gutter, 18px cards, 48px hit
targets, original line icons, a shared decorative Earth, and no ongoing animations. Actual viewport
controls layout: <600px single-column overview and 2-column node cards;
600–899px adaptive 2-column overview / 3-column nodes; >=900px a sidebar
with the same components. The main region scrolls independently to preserve
navigation in a short landscape or narrow window. No device-type sniffing.

## Important: current behavior

Opening the production entry displays unknown status, no synthetic connection,
no traffic values and no unsupported navigation. Only local appearance can
be changed. There is no daemon address, fetch, web socket, bridge to an
external application, root operation, secret, filesystem API, configuration
mutation, network API, automatic polling, or background tracking. The page
works without external fonts/images or JS frameworks. The Earth artwork
is a packaged local, historical texture, not a network map service. See
[GLOBE-MODEL-CANDIDATE](GLOBE-MODEL-CANDIDATE.md) for provenance and
strict region/aggregate activity gates.

The model validates the same fields and bounds of rust-control's v1
ReadStatus (platform/rust-control/src/model.rs), including canonical
decimal strings for u64 counters. It does not turn write capability flags
(set_mode, select_target) into browser actions. Authenticated host
adapters will eventually project additional read capabilities and
redacted data from a single matching owner/profile/revision/generation,
independently verifying owned resources/readiness and cleanup. No browser
transport or approval path is implemented here.

Current proposed projection for a future internal typed adapter, not an
advertised network endpoint:

| Field | Meaning |
|---|---|
| version:1, host | Strict schema version and known platform host type. |
| status | Existing Rust ReadStatus, never a browser-created state. |
| access | verified/unknown/not_applicable; core-ready does not itself prove attachment. |
| stopped_clean | true only after owned lifecycle/cleanup checks; a stopped core alone is not a stopped-clean host. |
| read_capabilities | Exact read-only flags: proxy_catalog, profiles, purpose_routes, diagnostics, traffic_totals, explicitly authorized active_traffic_ranking, supported desktop system_proxy_status or Android module_status. Separate from write capabilities. |
| proxies | Current visible group catalog only, cap 4096 rows; opaque IDs, redacted labels, exact leaf/group type, explicit classifier region IDs, one actual selection, fresh measured entrance/website latency or null. No URLs or credentials. |
| profiles | Cap 256 redacted records, plan only when confirmed; validated catalog and current loaded profile agree with the same ready token. Usage optional. No import metadata or subscription URLs. |
| routes | Rule-mode only, cap 160 records, redacted website/application presentation, target and verified status. “已载入” is not actual rule hit. |
| diagnostics | Bounded enumerated facts and statuses, no raw logs or paths. Desktop system proxy and Android module diagnostics require explicit platform-appropriate read capability. |
| traffic | Optional true cumulative counters from current ready owner; unknown absent, zero only actual zero. |
| traffic_ranking | Optional current active-connection aggregate, separate local authorization and same exact source token; scope=active, complete flag, up to 20 reviewed labels/null per applications/websites/nodes with independent decimal upload/download counters. Not history, billing or cumulative totals. |

Optional data without the corresponding declared read capability, unexpected
fields, malformed counters, inconsistent ready/stop, wrong platform flags,
non-current profile/selection references, unexpected region membership,
oversized catalog, URL-like/credential-like labels and unknown status are
rejected to OFFLINE. This UI-side validation is not authentication or
complete secret detection. Future host must issue safe labels and enforce
bounded serialization, freshness, privacy and authority. There is no
persistence of network data. The pairwise isNewerSnapshot helper rejects
older/stale versions, foreign host/owner and direct stopped-generation
resurrection; OFFLINE alone cannot admit a connected snapshot.
ProjectionSessionFence is a pure future adapter guard: bind a verified
owner/host to one authenticated session, retain stopped-generation and
per-profile revision high-water (256 IDs without eviction), and close
on malformed/offline input. Rejected stale input does not mutate the
fence; old callbacks cannot re-open a closed session. Only an authenticated
adapter may establish a new session and must discard old callbacks.
No wire reset, runtime connectivity, authentication or future host
authorization mechanism is implemented here.

Effective live-only read capabilities are suppressed unless Ready (and
purpose routing requires Rule mode). Explicit cleanup diagnostics must
agree with a stopped-clean receipt; a loaded route status requires its
confirmed explicit target, not unverified inheritance. All other values
still require authoritative host projection.

Navigation exposes only current read capabilities. Proxy search and same
host-classified regions combine; missing regions are hidden. The list renders
up to 60 DOM node cards per page and keeps measured numeric latency distinct
via accessible labels; missing latency is blank. Rule-only routing opens a
separate read-only page, not available in Global. The overview may show a compact active-connection ranking directly below
the subscription, only if a positive current observation is authorized.
Applications/websites/nodes use three local category buttons, three
initial rows with a local expand option to at most twenty, upload/down
values and bars relative to that category's largest row (not percentage
of all traffic). Unknown names are explicit and partial observations
marked. Zero, missing, pending, nonready or unauthorized data hides the
whole card, and each valid empty category has an honest empty state. No
rank names or values enter URLs, persistent storage, logs or outbound
requests; the disclosure is host-reviewed and separately permitted.
The browser never requests an actual sample and production OFFLINE
never displays fixture data. Local appearance is always
available with session-local theme only. Tools never expose platform-specific
features the host cannot report.

## Preview, verification and deployment scope

The deliberately separate tests/preview*.html and tests/globe-preview.html pages import only synthetic
fixtures and have a visible persistent banner. They are visual/test source,
not real host statuses, and must never be included in any production static
bundle. The actual production entry never imports fixtures, accepts URL query
switches, loads localStorage, or listens to cross-frame messages.

Deployable file allowlist for a future authenticated host (not served by
this candidate): index.html, styles.css, main.mjs, ui.mjs, model.mjs,
globe-model.mjs, globe-view.mjs, globe-texture.mjs, globe-atlas.mjs,
globe-earth-texture.jpg, brand-logo.png.
The brand PNG is an offline alpha-preserving size derivative of the approved artwork; it is not a live globe or traffic sensor.
Serve all via a trusted local adapter HTTPS/local IPC solution only after
security acceptance; serve modules with the appropriate JavaScript MIME.
The offline page has a restrictive CSP with connect-src 'none'; future
transport must deliberately relax only what is approved, and add appropriate
HTTP CSP headers including frame-ancestors, Host/Origin checks, session
authentication/revocation and bounded request/response schema. Never expose
raw controller/API URL, bearer, root shell, arbitrary files, universal method
calls, or direct approval from webpage content. Direct opening via file:
may not load ES modules according to browser security; that is not evidence
of a service. The HTML fallback still states unknown, without real activity.

Run:

    node --test tests/model.test.mjs tests/static.test.mjs tests/globe-model.test.mjs tests/globe-texture.test.mjs
    # Install Playwright + Chromium in isolated test tooling if not available.
    python tests/browser_test.py --screenshots /optional/output/directory

The browser tests use a temporary loopback-only static allowlist server
that shuts down when tests finish; it does not run any engine, read private
files, accept writes, access public servers, or emulate a production API.
Actual Chromium viewport/font/theme, accessibility interactions and
screenshots are synthetic visual acceptance, not device or daemon tests.

## Local candidate verification (5e614f4)

- Five production static files: 41,235 bytes uncompressed, 14,011 bytes
  summed independent gzip streams, with no third-party runtime dependency.
- 41 Node model/static tests passed, including 4,096 nodes, exact u64,
  capability and stale-token validation, no production fixture or transport.
- 58 real Chromium browser scenarios passed: nine viewport dimensions
  (320, 360, 393, 412, 600, 844 landscape, 899, 900, 1280) × three font
  sizes × both themes, plus production offline, keyboard/short-height,
  Global isolation and 4096-node pagination. No external requests, HTTP
  write methods or JavaScript errors. All assertions exercise the real HTML,
  styles and scripts. Chromium 158.0.8127.0 was isolated in test tooling;
  tests do not add any runtime package to the repository.
- The synthetic fixture screenshots are not connected-service/device
  evidence. No Android, Magisk, system proxy, network engine, Linux daemon,
  Windows/macOS host or authenticated controller has been launched.


### Exact local IPC publication fixture

`tests/local-ipc-publication.mjs` consumes only the bounded, already-verified
projection of a synthetic Rust local IPC test on stdin. The expected owner
and state version are provided independently by that trusted test host;
the frame cannot choose its own fence. The test exercises the same
`ProjectionSessionFence`, static model, home-only page selection and
retirement behavior as above. It is not a browser bridge or production
adapter. Do not add the test file to the static deploy allowlist. The
separate production entry remains OFFLINE until a reviewed host provides
a real authorized transport.

### Typed offline local host status port (`status-local-port.mjs`)

`status-local-port.mjs` provides `StatusLocalHostPort`, a fetch-free,
storage-free, timer-free session wrapper mirroring `plugin-local-port.mjs`
around `ProjectionSessionFence`. A trusted native host adapter may supply a
typed `{ read(scope), retire(scope) }` closure bound to an authenticated
`(owner, host)` scope; the port starts `OFFLINE`, serializes reads without
overlap, admits only strictly monotonic v1 status frames for the exact scope,
and fails closed to `OFFLINE` (calling `retire(scope)` once) on any foreign,
stale, malformed, or disconnected response. Production `main.mjs` and
`index.html` remain strictly offline.
