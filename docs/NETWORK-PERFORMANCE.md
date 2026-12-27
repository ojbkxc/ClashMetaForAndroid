# Network performance acceptance

The Android client preserves the subscription's explicit Hysteria2, VLESS,
AnyTLS and other protocol settings, TLS validation and network binding.
Optimizations reduce local overhead and recovery delays; throughput also depends
on the phone, radio link, node ingress/egress and server configuration.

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
The summary keeps each protocol and network pair separate. Unlabelled files
remain in their own `unknown` group. Keep distinct VLESS transports and nodes in
separate runs and summarize them separately. A short body with unfulfilled
Content-Length counts as failed unless the requested byte cap was reached.

Normal releases now use TUN; test legacy proxy-only only when comparing an old
build which actually supports it.

```sh
# On the phone: use the build's real numeric version code and your own HTTPS
# test resource. Example variables intentionally have no default value.
python3 tools/network_acceptance.py probe \
  --version-code "$BUILD_CODE" --network wifi --mode tun --protocol hy2 \
  --endpoint "$OWNED_HTTPS_RESOURCE" --confirm-owned-endpoint \
  --samples 5 --sample-mib 8 --budget-mib 40 --timeout 30 > wifi.jsonl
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
  --samples 20 --sample-mib 1 --budget-mib 20 --timeout 10 > switch.jsonl

# On desktop: opt-in single read-only snapshot of the exact authorized phone.
# Take baseline and end snapshots; do not reset battery counters.
python3 tools/network_acceptance.py snapshot \
  --version-code "$BUILD_CODE" --network wifi --mode tun --protocol hy2 \
  --serial "$OWNED_DEVICE_SERIAL" --confirm-owned-device > before.jsonl

# Local aggregation (no network requests).
python3 tools/network_acceptance.py summarize wifi.jsonl 4g.jsonl 5g.jsonl switch.jsonl
# Offline tests for the measurement/parsing code. They never contact endpoints.
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tools -p test_network_acceptance.py -v
```

The HTTPS probe performs only sequential GETs with trusted TLS, no redirect,
no cookies or auth, identity encoding and byte/time limits. There is no stored
response body, private URL or serial number in output; the byte budget counts
sample body bytes, excluding DNS, TLS and protocol overhead. The URI must not
contain user information, query strings or fragments; use a dedicated test
resource without credentials in paths. An HTTP status, DNS/TLS/socket failure,
empty response or interrupted transfer remains a failed sample. Headers time
includes DNS/TCP/TLS/request latency, not node RTT. Throughput uses successful
sample body bytes and elapsed body read time (decimal Mbit/s); very small samples
have no throughput estimate. The UDP test checks a nonce reply and reports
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

| Case | Evidence to record |
| --- | --- |
| Stable Wi-Fi, 4G, 5G (each available network) | A/B build code, actual test-client path, five or more successful/failed sample outcomes, median throughput, median/p95 headers and request latency, min/max variation. |
| Wi-Fi → cellular and cellular → Wi-Fi with active traffic | Manual switch UTC marker, app diagnostic path loss/change/recovery events, failures and first confirmed successful owned endpoint request, expected egress before/after. Repeat at least three times. |
| Wi-Fi loses link, cellular unavailable (and recovery) | No false successful reading during loss; record failure window and first successful request after link returns, without assuming the app can overcome unavailable radio. |
| IPv4 / IPv6 availability | Repeated tests with user-owned v4/v6 endpoint and expected route. The UDP probe reports selected address family without addresses; mark unsupported or unreachable explicitly, not automatically passed. |
| Busy UI plus transfer | Open/close proxy list and diagnostics during bounded transfer; compare app CPU/PSS and frame counts before/after. Confirm no group serialization freeze or capture-induced stall. |
| Root previously enabled then disabled | With explicit test authorization only, verify cleanup result and that ordinary TUN still routes the included test client. Never enable legacy unsafe Root operations or alter kernel settings for benchmark purposes. |

## Diagnostic interpretation

The app journal records `NETWORK_PATH_CHANGED` (0 unavailable, 1 path selected)
and `DNS_CHANGED` (number of addresses), not SSID, IP or operator data. Export
it from the app's unified diagnostic page as needed. Use exact UTC markers to
correlate these events with request failures and recovery; the change event is
a system-observed selected path transition, not proof of 4G/5G or Internet access.
Do not classify cellular priority as a particular radio generation.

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
