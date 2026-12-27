# Network performance acceptance

The Android client must preserve the subscription's explicit Hysteria2, VLESS,
AnyTLS and other protocol settings, TLS validation and network binding. Client
optimizations improve overhead and recovery; throughput still depends on the
device, radio link, node ingress and egress, and server configuration.

## Repeatable test setup

Use an authorized test node and a test HTTP/UDP endpoint under your control.
Pin the same phone, app build, subscription, node, transport, endpoint, access
network and test duration. Compare the previous and candidate builds, alternating
them to reduce time-of-day effects. Do not publish credentials or subscription
URLs in logs or reports.

- Measure TCP and UDP/QUIC throughput separately on Wi-Fi and mobile data.
- Exercise ordinary proxy-only mode and TUN separately; they cover different
  traffic paths. For TUN, verify IPv4 and IPv6 when the network supports them.
- Use a sufficiently large transfer and repeat measurements, record median and
  variation; include connection setup latency, failed requests and stalls.
- During continuous traffic, switch Wi-Fi/mobile data, lose/recover a link,
  open/close node list and diagnostics, then watch reconnect success and p95
  request latency. Verify original traffic never moves to an unintended path.
- Check actual node RTT independently of route-health website timings.
- Capture app/core CPU, memory/PSS, GC pauses, dropped logs, packet loss and
  frame timing if available. Do not infer a throughput gain from APK size,
  ping, buffer setting requests or a successful unit test.

## Release gates

- Preserve explicit provider bandwidth, transport, fingerprint, certificate,
  obfuscation, UDP, IPv6 and reuse settings, including unsupported combinations
  failing clearly rather than silently selecting another protocol.
- Socket options are optional and bounded; preserve larger existing buffers,
  keep OS routing protection, and never reset device-global kernel settings.
- No full node-group JSON generation for the homepage's selected-node view;
  lazy node-page loads and coalesced logs should not starve transport.
- Run the native Go and Android/JVM regressions and verify the original release
  signer and ARM64-only APK before publication.
