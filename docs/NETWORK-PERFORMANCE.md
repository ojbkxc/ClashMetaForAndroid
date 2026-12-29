# Network performance acceptance

The Android client preserves the subscription's explicit Hysteria2, VLESS,
AnyTLS and other protocol settings, TLS validation and network binding.
Optimizations reduce local overhead and recovery delays; throughput also depends
on the phone, radio link, node ingress/egress and server configuration.

## Client-side optimizations after build 200033

- Cache selected physical-network snapshots, avoiding repeated full scans when
  concurrent probes validate a path; honor independently observed legacy
  default-route loss and preserve live capability checks.
- Convert TUN connection-owner endpoints directly from numeric IPs; reduce
  JNI allocations without changing ordinary routing or introducing DNS lookups.
- Dispose of freshly parsed, never-installed AnyTLS, Hysteria2 and VLESS
  transport clients after subscription validation or rejected route overlays.
  Do not close installed adapters or tune server-specified protocol options.
- Scope homepage selected-node eligibility to one exact provider member.
  Keep direct RTT, proxy health checks and generation/version guards separate.
- Avoid duplicate native purpose-route receipt reads and repeated eligibility
  scans within the same configuration transaction. Keep all fingerprints and
  individual rule checks.
- Filter configured-out debug events before copying to Android logcat; retain
  the existing core diagnostic level policy and explicit application events.

The follow-up reliability pass also combines DNS and connection reset work
on actual physical-network changes; serializes temporary configuration parsing
with live application; cancels speculative authenticated account requests when
the home screen is no longer visible or manual sync takes priority; reduces
legacy process lookup and exact node-switch preparation overhead.
Exact static quota/expiry information labels are omitted from explicit URLTest
and Fallback lists only when another concrete static proxy remains. Manual
selectors, dynamic/filter-driven groups, transport parameters, authored health
check intervals, credentials, and source subscriptions are preserved.

On an IPv4-only default path, replacement of its sole usable IPv4 source
invalidates the old connection set even when Android keeps the same network,
gateway and DNS. A dual-stack path, multiple candidate addresses or an
unknown source cannot trigger this additional reset. While the same interface,
default routes and NAT64 prefix remain in place, an ambiguous address snapshot
keeps the last unique IPv4 source for comparison when a sole source returns.
The observer snapshots existing trackers before updating DNS and interface
state. It waits for up to eight concurrent closes and skips new or replaced
trackers.

On a physical path change, used static Hysteria2 and AnyTLS clients retire
their QUIC and idle TLS sessions. The next request creates a fresh client.
Ordinary streams on the same path still share sessions. Pending opens on
these clients and plain TCP VLESS are canceled, and late results are closed.
DNS-only updates keep the sessions. Provider-managed, chained, multiplexed
and explicitly bound routes retain their upstream lifecycle.

For Hy2 without an independent handshake timeout, the per-client queue
covers session acquisition on the first open and later reconnects. A
waiting TCP or UDP caller can leave when canceled. UDP destination
resolution happens outside this queue. Active streams transfer in parallel.
The guard preserves the configured timeout and starts no additional dial.
A failed UDP setup restores the original destination IP before a retry.
During a handoff, up to four detached, idle AnyTLS or Hy2 clients are closed
in parallel. In-flight adapters are still disposed by their last pending dial.

AnyTLS starts a cleanup timer only when an idle session is pooled. The
timer stops rescheduling after the pool drains. Expired sessions are
discarded before reuse, subject to the configured minimum idle count.
If opening a stream on a reused session fails with a typed closure, broken
pipe or reset while writing the control frame, the client may open one
fresh session within the original context. This path never resends a
destination or application data. Cancellation, refusal and timeout alone
do not trigger it. The original deadline also covers the first destination
write. A failed write or an early FIN during setup retires the session
without replay. Disabled reuse stays disabled.

VLESS REALITY profile checks reject a URL or a host with a port in the
server name, and reject an explicit TLS-off setting. The provider still
controls the server name, key, short ID and Vision flow. Verify those values
against the server when the REALITY stage fails.

The loopback tests exchange data before and after a simulated handoff
using standard and Salamander Hy2, AnyTLS, VLESS over TLS and VLESS
REALITY with Vision. All servers and the TLS target run locally using
test credentials. Measure time to the first successful request
through the selected route after a handoff separately from direct node RTT.

In mixed groups the direct probe batch and its UI totals omit exact
subscription information labels. Single-node retests and hints-only lists
remain available. Custom and dynamic provider checks retain their own inventories. A fresh site failure remains visible beside a successful endpoint
RTT and excludes it from the successful latency sort buckets until expiry or
a successful retest. This display policy does not select a different proxy.

Both Android native logging sinks remove links before delivery. Profile
load failures report fixed storage or format codes. Do not include live
subscriptions, link credentials or device network details in test fixtures.

These reduce client-side work, connection setup overhead and stale-path
competition. Unit tests and synthetic selection benchmarks do not establish
real-world 4G/5G/Wi-Fi throughput improvements. Use the controlled matrix below.


## Mixed static subscription health checks

Direct endpoint tests use up to six workers. They do not turn a TCP port
result into website success or attempt an unauthenticated QUIC probe
when a Hysteria2 profile skips certificate verification.

For static profiles of up to 64 rows with mobile transport guards, a standard
HTTPS 204 check can be shared by automatic groups covering the same ordered
list of all real nodes. A manual selector can join when its other entries
are those same groups or exact information labels duplicating a real
transport. Membership, fallback priority, manual choices, lazy timers and
configured intervals are unchanged. Custom checks, additional provider
tasks, filters and mismatched inventories follow the original provider path.

The shared website batch uses up to six workers, interleaving AnyTLS,
Hysteria2 and VLESS in the work queue only. Each test retains the standard
five-second timeout, starting when a worker takes it. Overlapping checks
and requests within one second after completion share a result. This reduces
duplicate handshakes but can lengthen a batch when many nodes time out.
A handoff cancels queued work, fences old URL history writes and starts
the next path with an empty batch cache. It does not itself send any probes.
A manual batch joining an earlier check can report fewer newly completed
website samples than the total number of fresh results in the UI.

The first six website slots rotate across available protocols. Subsequent
slots distribute the remaining workload by protocol count. Within each
six-slot block the queue favors distinct configured server names, keeping
those protocol slots. Direct tests spread their admitted list separately.
No extra DNS query or synchronization barrier is involved. Different host
names may still point to one server. After a current-path shared check,
URLTest refreshes its cached choice on demand and retains configured
tolerance and healthy pins. Fallback considers earlier healthy members when
a pin fails. Concurrent dial failures share one in-flight recovery check per
group. Canceled requests do not count toward this threshold.

## Repeatable, opt-in test setup

Use a phone authorized for testing and your own test node plus HTTP/UDP endpoints
under your control. No public speed-test service, provider request, default
endpoint or automated network switching is assumed. Pin the same phone, build,
subscription, node, transport, endpoint, access network and duration. For A/B
measurements alternate old/new builds and repeat at least five times; don't publish
credentials, SSIDs, addresses, operator identifiers, subscription URLs or raw
endpoint logs.

The scripts use Python 3 standard library only. Run the **probe on the Android
phone** in an explicitly included test client (for example a terminal app with
Python), not in a desktop adb shell or on the server. Verify the test client's
traffic is included by the current TUN/app-split policy and verify the expected
egress at your own endpoint before interpreting results. A desktop probe is only
a control measurement. A network label is supplied by the tester after checking
the device, not inferred from the timing or claimed as verified telemetry.
Pass `--protocol hy2`, `--protocol vless` or `--protocol anytls` after checking
the selected node and egress. Repeat each protocol on Wi-Fi, 4G and 5G.
The summary keeps each protocol and network pair separate, and also separates
measurement cohorts, requested transfer size, timeout and sample interval.
Create a fresh random 16-hex-character cohort token (for example
`python3 -c 'import secrets; print(secrets.token_hex(8))'`) for every distinct
phone/node/transport/endpoint/test-client-path setup, reuse it **only** for the
matched old/new builds, and supply it with `--cohort "$COHORT"`. This is a
manual comparison label, not proof that those conditions actually matched.
Keep the private mapping of the token to the test setup offline. Do not put
hostnames, node names, addresses or credentials in the label. Distinct VLESS
transports and nodes must use distinct cohorts. Files without the new labels
remain readable but the summary marks them as uncontrolled; do not treat
them as controlled A/B results. A short body with unfulfilled Content-Length
(or valid partial-response Content-Range) counts as failed unless the requested
byte cap was reached. A short **complete** body proves reachability but
produces no fixed-size speed estimate.

Normal releases now use TUN; test legacy proxy-only only when comparing an old
build which actually supports it.

```sh
# On the phone: use the build's real numeric version code and your own HTTPS
# test resource. Example variables intentionally have no default value.
python3 tools/network_acceptance.py probe \
  --version-code "$BUILD_CODE" --network wifi --mode tun --protocol hy2 \
  --endpoint "$OWNED_HTTPS_RESOURCE" --confirm-owned-endpoint \
  --cohort "$COHORT" --samples 5 --sample-mib 8 --budget-mib 40 --timeout 30 > wifi.jsonl
# Repeat with --network 4g and --network 5g only when the phone actually displays
# that radio/network type; mark uncertain readings unknown. Choose a smaller
# explicit data budget on metered links.

# Optional: own UDP echo server that returns the exact 32-byte request.
python3 tools/network_acceptance.py udp \
  --version-code "$BUILD_CODE" --network 5g --mode tun --protocol hy2 \
  --host "$OWNED_UDP_HOST" --port "$OWNED_UDP_PORT" --confirm-owned-endpoint \
  --family auto --samples 20 > udp.jsonl

# During manual Wi-Fi/cellular changes: use small bounded samples and label the
# run switching. Note the switch time (UTC) and endpoint verification separately.
python3 tools/network_acceptance.py probe \
  --version-code "$BUILD_CODE" --network switching --mode tun --protocol hy2 \
  --endpoint "$OWNED_HTTPS_RESOURCE" --confirm-owned-endpoint \
  --cohort "$SWITCH_COHORT" --samples 20 --sample-mib 1 --budget-mib 20 --timeout 10 > switch.jsonl

# On desktop: opt-in single read-only snapshot of the exact authorized phone.
# Take baseline and end snapshots; do not reset battery counters.
python3 tools/network_acceptance.py snapshot \
  --version-code "$BUILD_CODE" --network wifi --mode tun --protocol hy2 \
  --serial "$OWNED_DEVICE_SERIAL" --confirm-owned-device > before.jsonl

# Local aggregation (no network requests).
python3 tools/network_acceptance.py summarize wifi.jsonl 4g.jsonl 5g.jsonl switch.jsonl
python3 tools/network_acceptance.py matrix wifi.jsonl 4g.jsonl 5g.jsonl
# Offline tests for the measurement/parsing code. They never contact endpoints.
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tools -p test_network_acceptance.py -v
```

The HTTPS probe performs only sequential GETs with trusted TLS, no redirect,
no cookies or auth, identity encoding and bounded requested body size. There is no stored
response body, private URL or serial number in output; the byte budget counts
sample body bytes, excluding DNS, TLS and protocol overhead. The URI must not
contain user information, query strings or fragments; use a dedicated test
resource without credentials in paths. Supply an immutable incompressible resource
at least as large as the requested sample, returning 200 or an exact zero-based
206 byte range. Compressed responses, invalid ranges, other status codes,
DNS/TLS/socket failures, empty responses and interrupted transfers are failed
samples. TLS trust setup is reused across the run; each GET uses a newly opened
HTTPS connection. Headers time includes DNS/TCP/TLS/request latency, not node
RTT or setup of the local trust store. The configured timeout applies to
socket operations and one request deadline checked through headers and body;
OS DNS resolution or a blocked protocol read can overrun that deadline before
Python regains control. Such overrun attempts are failures, not fast samples;
the tool is not a strict wall-clock process watchdog.

Throughput uses only successful transfers filling the exact requested byte cap
(at least 64 KiB), and elapsed body read time (decimal Mbit/s). A valid short
resource does not count as an intended-size measurement. The summary separates
partial-budget caps and reports the planned, attempted, failed, full-size
and budget-skipped counts in a `probe_run` record. Skipped attempts are not
pretend failures or successes. Duplicate records with the same random run
and sample number are counted once; conflicting records are rejected.
A footer is not a successful connection. The summary checks each tracked
run's complete sequence, identity, outcome counts, requested/body byte bounds
and budget exhaustion when planned samples were skipped. Missing or
inconsistent run data sets `coverage_status=incomplete`; historical rows
without run identifiers are `untracked`. A footer with no retained samples is
an input error rather than a zero-failure run. Run-coverage counts are per
sample-size summary, so do not sum them across cap groups. All rate metrics
describe observed samples only; `observed_success_pct` includes valid short
responses, while `observed_full_size_success_pct` requires the stated exact
byte cap. `failure_pct` remains the observed subset rate for compatibility.
Only `comparison_eligible=true` means that the locally retained run data has
both matching labels and complete coverage. This is a necessary, not
sufficient, requirement for controlled A/B interpretation; it cannot detect
a completely omitted run or verify device/path labels independently.
Maintain the planned run worksheet and include all original JSONL files.
`request_p95_ms` still measures successful requests; `attempt_p95_ms`
includes actual failed attempts. `full_payload_goodput_mbps` divides the
completed exact-size payload bytes by all attempted request durations (including
failed/short attempts), excluding deliberate intersample sleep. It is null
when duration data is incomplete, and is **not** sustained line rate.
Do not pick only successful speed samples or compare incompatible cohorts;
report the full-size success count, failure rate and both goodput and body
speed. The UDP test checks a nonce reply and reports
endpoint echo RTT/loss, not node RTT or QUIC throughput. Use the app's direct
endpoint RTT measurement for actual node latency; if it shows proxy fallback,
record that separately rather than labeling it direct.

For sustained TCP or UDP goodput, optionally run a trusted iperf3 client inside
the included phone test app against your own iperf3 server. Use short bounded
runs (e.g. `-t 10 -b 2M` for UDP, do not run unlimited traffic on metered links);
capture JSON locally and identify transport, direction, node and authorized
egress separately. UDP echo or iperf3 UDP does not prove QUIC throughput. Test
QUIC only with an authorized QUIC endpoint/client that actually supports it;
no proxy protocol, TLS or obfuscation should be changed simply for measurement.

## Acceptance matrix

The offline `matrix` command outputs nine TUN cells per observed TUN build.
Each cell keeps cohorts, sample sizes, timeouts and pacing separate.
`missing` means there are no matching samples. `unverified` withholds
metrics when no group has complete, labeled records. `under_sampled`
means no eligible group has five attempts. `recorded` means at least one
eligible group has five or more attempts, even if every request failed.
Review each group and the egress checks before comparing builds. Neither
automatic network detection nor a pass verdict is provided. Control and
switching samples cannot fill a stable TUN cell.

| Case | Evidence to record |
| --- | --- |
| Stable Wi-Fi, 4G, 5G (each available network) | A/B build code, actual test-client path, five or more successful/failed sample outcomes, median exact-size body throughput, all-attempt goodput/failure rate, median/p95 headers and request latency, all-attempt p95, min/max variation. |
| Wi-Fi → cellular and cellular → Wi-Fi with active traffic | Manual switch UTC marker, app diagnostic path loss/change/recovery events, failures and first confirmed successful owned endpoint request, expected egress before/after. Repeat at least three times. |
| Wi-Fi loses link, cellular unavailable (and recovery) | No false successful reading during loss; record failure window and first successful request after link returns, without assuming the app can overcome unavailable radio. |
| IPv4 / IPv6 availability | Repeated tests with user-owned v4/v6 endpoint and expected route. The UDP probe reports selected address family without addresses; mark unsupported or unreachable explicitly, not automatically passed. |
| Busy UI plus transfer | Open/close proxy list and diagnostics during bounded transfer; compare app CPU/PSS and frame counts before/after. Confirm no group serialization freeze or capture-induced stall. |
| Root previously enabled then disabled | With explicit test authorization only, verify cleanup result and that ordinary TUN still routes the included test client. Never enable legacy unsafe Root operations or alter kernel settings for benchmark purposes. |

## Regional field-test worksheet (authorized devices only)

Repeat the same worksheet wherever the app is used, including in mainland
China if an authorized tester and owned endpoints are available. This is an
availability/stability acceptance test; it does not establish evasion of
monitoring, a reason for a remote block, or guaranteed regional reachability.
Do not change production transport or validation settings just to make a
measurement pass.

1. Record anonymous cohort, signed APK build code, user-observed network
   (Wi-Fi, 4G, 5G or unknown), node protocol, confirmed egress (yes/no/unknown)
   and test-client inclusion (yes/no/unknown). Keep the identity mapping
   offline. If the egress/inclusion cannot be verified, the path is
   unverified, not a passing proxy measurement.
2. Check the owned HTTPS resource through the separately authorized control
   path, with its own cohort and `--mode control --protocol unknown`. Verify
   the resource serves the intended immutable bytes and valid certificate.
   Record all failures. A failed control makes endpoint availability
   uncertain; do not blame only the app. For the proxy run, retain the
   unmodified configured node, own endpoint, radio and included client.
3. Use a three-protocol × three-network matrix (AnyTLS, VLESS, Hysteria2;
   Wi-Fi, 4G, 5G), for each available combination. Alternate prior/new APKs
   with the same cohort and at least five comparable runs per build.
   Each run uses five 1 MiB samples (5 MiB cap) for basic reachability;
   separately run the larger 8 MiB throughput samples where the tester
   authorizes the data budget. Keep every attempt, including zero-success
   runs. Don't substitute a working protocol for a failed one or claim
   a different radio/access network was tested.
4. Analyze each cell with `summarize`; report successes/attempts, failure
   phases and reasons, all-attempt p95, exact-size goodput, and body-only
   speed. Compare only identical payload sizes, endpoints and path settings.
   When the control fails as well, record the failure as not isolated.
   If direct node measurement succeeds but proxy health/end-to-end access
   fails, keep those observations independent. DNS/TCP/TLS/HTTP phase does
   not establish the cause of a regional access problem.
5. Repeat Wi-Fi→cellular, cellular→Wi-Fi, and offline→recovery manually on
   each available protocol at least three times. Mark the physically selected
   path restored by observation of the phone's network UI (not a successful
   request), using UTC from the same test phone. Start probing before the
   transition, continue until there are enough post-change samples. Do not
   manually change node or transport during the trial.

For each separate switching trial, use the earlier `probe --network switching`
command with a fresh cohort for the specific transition setup (matching prior
and new build trials reuse the controlled cohort). Then analyze only that run:

```sh
# RESTORED_UTC is a tester-observed ISO-8601 UTC marker from the test phone.
# No default timestamp or external request is supplied.
python3 tools/network_acceptance.py recovery switch.jsonl --restored-at "$RESTORED_UTC"
```

The offline recovery command checks one complete 1–60-sample run, rejects
missing/duplicate/conflicting rows and inconsistent wall/monotonic clocks,
and requires a pre-marker full-size success to establish a baseline.
Overlapping requests are counted separately and not credited. It reports time
from the marker to the first post-marker full-size request completion, and
to two consecutive full-size completions; any intervening failure or
short/capped response breaks that consecutive streak. No success or
confirmation becomes `not_confirmed`; no pre-marker success becomes
`baseline_not_established`; no post-marker samples becomes
`no_post_marker_samples`. Report these separately, not as zero recovery
latency. A prior two-success confirmation can still be followed by more
failures: report the entire post-marker failure count and observation window.
The recovery command reports post-marker success and exact-size success
percentages, subsequent samples/failures/full-size successes after
confirmation, and `stable_through_observed_end`. This last field is true
only when at least one more full-size sample was attempted after confirmation
and every subsequent sample was full-size successful; false means the
following observations did not all succeed at that size, and null means no
post-confirmation evidence. It cannot rule out outages between probes or
after the run ends. These completion times include probe cadence and transfer
time, and are observational measurements, not the instant service or core
connectivity recovered.

Agree on the acceptable failure rate, goodput and recovery tolerance for
the specific test setup before examining the A/B results. A fixed universal
threshold for all networks, nodes and radio conditions would be misleading.
Missing, censored or unverified cells stay explicitly unverified; never
report an unperformed location, build or protocol as passed.

## Diagnostic interpretation

The app journal records `NETWORK_PATH_CHANGED` (0 unavailable, 1 path selected)
and `DNS_CHANGED` (number of addresses), not SSID, IP or operator data. Export
it from the app's unified diagnostic page as needed. Use exact UTC markers to
correlate these events with request failures and recovery; the change event is
a system-observed selected path transition, not proof of 4G/5G or Internet access.
Do not classify cellular priority as a particular radio generation.

The app's retained `NETDIAG v1` diagnostic summary is a troubleshooting aid.
It separates direct measurement outcomes, website checks, DNS maintenance,
and transport setup snapshots. A transport `handoff`, a dispatched DNS reset,
or a selected/validated physical network does not mean that an end-to-end
request succeeded. Probe observations may replay; transport snapshots are
cumulative maxima (not sums); the capture queue is bounded and clear or
restart can lose history. Use typed stage counts to decide which component
to inspect, not to calculate overall reliability. Calculate observed
success rates and recovery only from complete controlled HTTPS probe runs.


### Distinguishing a failed node measurement from a failed HTTPS transfer

An in-app direct node measurement, the app's proxy/URL health check, and this
controlled HTTPS transfer are different measurements. In particular, a TCP
connection to an AnyTLS entry or a TLS certificate check is not evidence that
the AnyTLS application handshake completed; neither is a fast DNS response.
A proxy health check covers the selected adapter and its configured HTTP test
endpoint, while a separate authorized HTTPS transfer measures the included
test client's end-to-end path. Do not use either to infer the other's failure
stage. Never change validation, SNI, credentials or transport mode to force
a successful reading.

For each failed sample, the acceptance tool records only fixed codes:

| Endpoint-client phase | Meaning |
| --- | --- |
| `dns` | The local endpoint resolver raised a name-resolution error. |
| `dns_or_tcp` | Failure before endpoint TCP setup completed; timeout or generic I/O cannot always be separated from resolution. |
| `tcp` | A refused/reset/aborted socket while establishing the endpoint connection. |
| `tls` | The endpoint TLS handshake was the current phase, including a timeout or validation error. |
| `http_request` / `http_headers` | Failed writing the request or reading the endpoint's response headers. |
| `http_response` / `http_body` | Invalid status/encoding/range, or empty/truncated/interrupted response body. |
| `unknown` | No reliable phase available (including older records). |

`reason` distinguishes DNS/TLS/timeout/I/O errors and HTTP payload/status
failures; for example a TLS record error during body reading is an
`http_body` failure with reason `tls`, not necessarily a failed handshake.
The summary separately counts failed samples by phase and by reason from a
fixed whitelist (no raw errors, URLs, IPs or node names). Every failed sample
appears in both denominators, including unknown. These phases are observations
from the test client, **not** the proxy core's AnyTLS DNS/dial/TLS/authentication
or proxy application handshake stages; TUN may accept the client's socket
before the core connects its remote transport. Do not claim an AnyTLS password,
certificate, server or node fault from the HTTPS phase alone.

For an AnyTLS failure, reproduce on two stable networks and one controlled
manual transition if available, using the same authorized node and a separate
owned HTTPS resource. Note UTC times and outcomes of direct measurement and
proxy health check separately, then correlate the test client's
`started_at_utc` and `at_utc` (end) with the app's export (convert its local
timestamps to UTC if necessary). Record the time window, known network label,
protocol and build, whether the node test was direct or proxied, whether
subsequent requests succeeded, and exact fixed diagnostic codes. Do not share
the subscription or endpoint/node addresses, account or credentials.
A path event inside the request interval is useful correlation, not definite
causation. If there is no core handshake-stage evidence, report that stage
as unknown rather than interpreting a generic transport failure.

The read-only adb snapshot emits only numeric app process counters, PSS/RSS where
available, package frame counts and whole-device battery level/temperature/charge
counter. Missing/permission-limited fields stay absent/null; no raw dumps are
retained. If process start ticks differ, CPU counter deltas are invalid. If
`clock_ticks_per_second` is known, CPU-seconds delta is ticks delta divided by
that value; divide by measured wall interval for average CPU core usage. Frame
counts are cumulative, and battery readings are whole-device signals, not
app-specific energy usage. Use identical screen brightness, charging state,
test interval and workload for battery comparisons; a short run with unchanged
percentage is inconclusive. A dedicated controlled battery/CPU instrumentation
session may be needed to claim an energy improvement.

### DNS lifecycle on Android

The pinned core patch publishes an immutable system DNS list atomically.
A system DNS update or Android cache flush advances its generation, even
when the addresses match. Each resolver swaps its cache and in-flight query
group together on next use. An old answer finishing late cannot repopulate
the new cache. Connection cleanup may still complete asynchronously.
The local regression holds back an old DNS answer, completes a new query,
then releases the old answer and verifies the new value stays cached.
Concurrent publication is covered by the DNS race tests.

## Release gates

- Preserve explicit provider bandwidth, transport, fingerprint, certificate,
  obfuscation, UDP, IPv6 and reuse settings, including unsupported combinations
  failing clearly rather than silently selecting another protocol.
- Socket options remain optional and bounded; preserve larger existing buffers,
  keep OS routing protection, and never reset device-global kernel settings.
- No full node-group JSON generation for the homepage selected-node view;
  lazy page loads and coalesced logs should not starve transport.
- Require no unexplained egress/path mismatch, DNS leaks, unexpected disconnects,
  or sustained regressions in controlled repeated samples. Record every
  unperformed case explicitly; a script, APK size, ping or passed unit test
  is not evidence of throughput or cellular recovery gains.
- Run native Go and Android/JVM regressions and verify the original release
  signer and ARM64-only APK before publication.

This repository's automated script tests are mocked/local. Real radio, node,
throughput, switching recovery, CPU and battery results require an authorized
Android device and owned test endpoints. Do not invent such measurements from CI.

## Reading a diagnostic export

Export from the app's Logs page immediately after reproducing the issue, and
send the exported text file rather than pasting a long excerpt. The footer
`# End of retained application diagnostics` distinguishes a complete text
export from a truncated copy. Even a complete export covers only retained
records, not deleted, rotated or unobserved activity.

A TCP entry-port RTT is not a proxy connection, and a proxy connection setup
return is not proof of successful authentication or website access. Compare
direct, setup and website evidence separately. The 200035 cellular capture
showed VLESS direct TCP reachability for 3/3 entries and website health 0/3;
that establishes different outcomes, not a particular remote failure cause.
Check the selected node against one known working, authorized test resource
and compare the client's diagnostics with corresponding server-side logs
when available. Do not publish subscriptions, credentials, raw target
addresses, traffic content, or device identifiers.

A failed health check may involve connection establishment, TLS, a read
deadline, or an unexpected HTTP response. Do not collapse these into proof
of blocking or classify missing observations as successful. Keep actual
protocol and configured checks unchanged while diagnosing the failure.

### Anonymous per-node receipts (build 200038)

The 200037 cellular report showed 19 real nodes in one website-history batch
(4 AnyTLS, 11 Hysteria2 and 4 VLESS), but 57 retained terminal website attempts.
Those are independent observations, not 57 unique nodes. Exact matching static
health checks can share a single six-worker scheduler; custom checks, distinct
memberships and dynamic providers retain upstream semantics. The 19-node local
regression checks that three identical workloads coalesce to 19 attempts and
that selection does not change.

`NETDIAG v2` receipts associate a direct or website terminal result with an
opaque runtime node identifier and, when available, a batch identifier. These
identifiers are not node names, IP addresses, credentials, or persistent
identities; a zero batch denotes an unscoped observation, not a common batch.
A direct receipt is supplementary to the v1 direct aggregate; website receipts
replace the earlier terminal records, not the website-history summaries. Do
not add direct reachability and website responses together, or infer a failure
rate from independent retained batches. DNS and TLS-alert classification use
typed errors only; generic failures remain unknown. Retired-path results must
not overwrite current health history or appear as current-path successes.

`NODE_STABILITY` uses the last 2–10 unambiguous, dated website observations
per runtime node, with at most one receipt per scoped batch. It excludes
cancellations, duplicate timestamps, direct probes and unscoped results.
It is omitted if tracking capacity was exceeded. The percentage and
median successful delay use integer units. The consecutive failures cover
only this retained window and can span networks. These rows are diagnostic
only and never override a manual choice.

Transport phases include Hy2 queue wait, open and QUIC dial, VLESS connect,
TLS or REALITY and stream setup, and AnyTLS connect, TLS, reuse and reopen.
These are nested measurements. Do not add them to the TCP/UDP totals.
`reality_auth` denotes the explicit REALITY verification failure in the
pinned core. Generic error strings do not qualify. Neither that result nor
a timeout proves which server setting or network condition caused it.
`coverage/skip_verify` counts wrapped static Hy2 and AnyTLS entries explicitly
skipping certificate verification after excluding known information aliases.
It does not test certificates. Before removing that setting in a subscription,
verify the issued chain and server name on the actual service, then test the
updated profile. The client does not silently rewrite trust settings.
