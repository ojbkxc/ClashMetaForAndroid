# Optional native market HTTP candidate

Independent pinned ureq + TLS/URL graph, not added to base APK/desktop. The production GitHub entry remains private, inactive until the native host issues an independently reviewed exact transfer lease. Exact official repository and HTTPS CDN path allowlist, one manual redirect, no inherited proxy, no cookies/credentials. Real loopback tests cover Range/ETag/length/EOF and rejection. No live production URL request. Persistent file staging independently checks headers and final package SHA/Ed25519; neither network nor catalog consent equals installation or execution authorization. Worker's deadlines and revocation require further integration (synchronous DNS/IO can exceed nominal timeout).

## Optional Linux transfer coordinator (candidate)
The `linux-transfer` feature compiles a private coordinator. The separate native consent candidate supplies an exact-job revocable consent authority (scope: native-owned private root, pin, release asset and committed catalogue revision). The contract supplies current signed-market trust, package trust, trusted time and checkpoint under host serialization for each operation. The only non-test transport is the fixed official GitHub path; test-only transport injection cannot become a public arbitrary URL download. Consent and current catalogue are checked before opening/resuming, after receiving headers, before and after each read, at pause and finish. A separate explicit local owner cancellation is possible after revocation. Cancellation is not automatic deletion of unrelated files. Installation/execution remains separately authorized.

The synchronous HTTP operation can hold the host guard until DNS/read returns; this is not instant revocation or pause. A production asynchronous worker, native UI wiring and real official HTTPS interoperability remain open. The optional Linux CLI below uses actual native owner consent; loopback transport tests use synthetic authority. No base APK dependency or public route.

## Optional foreground Linux consent CLI

Build only when needed with `--features linux-native-consent`. Use
`lxseek-plugin-transfer review|download|resume|download-pause-after=N|resume-pause-after=N`
followed by these exact arguments in order:

    --market-trust ABS --market-sha256 HEX --package-trust ABS --package-sha256 HEX
    --checkpoint-root ABS --job-root ABS --index ABS --index-sig ABS --plugin ID

The existing private checkpoint and signed index must match both pinned trust
files. A controlling foreground terminal displays the exact offer and requires
a fresh random challenge; it does not accept piped approval. Review mode is
network-free. Other modes use the fixed official HTTPS transfer only; pause
is explicit after N verified chunks, and resume requires a fresh approval.
A five-minute lease bounds the operation; checks cannot interrupt synchronous
DNS or reads immediately. The CLI stages and verifies packages, never
installs or executes them. It is not a graphical market, production trust
provisioner or background scheduler. Native PTY regression covers genuine
review, incorrect response and trust changes, without live production access.
