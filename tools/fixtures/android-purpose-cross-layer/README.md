# Android purpose-routing cross-layer synthetic fixture (opt-in only)

Base CMFA 086d3416b80f6b41b6f84aeca6d7509bc1f1b803; Android FFI e182554db37682b81204f56c4960fec6e677ef6e; native Meow 5ace53975cb654b8d26b7359bbe7390cb2c7ef61. Existing production wiring flag unchanged. No APK, Android device, TUN, real subscription link/credentials or proxy destination. Independent test-only candidate.

## Run in an existing isolated Linux namespace

Existing pinned local meow-android Git source, cached Cargo dependencies, Rust 1.100.1, JDK 21 and ten SHA256-pinned Maven JVM artifacts (Kotlin 2.1.0, serialization 1.3.3) are required. No network dependency fetch or automatic privilege changes. Example:

    python3 -B tools/fixtures/android-purpose-cross-layer/run.py \
      --meow-android-source /local/pinned/meow-android \
      --jvm-dependencies /local/pinned-jvm-jars

Runner requires loopback-only functional network namespace; no fallback. Exact source/runtime digest and existing prepared FFI lock verified. Full pinned JNI cdylib selected from compiler artifact receipt. Work in temporary private directory; no publishing or signing.

1. Uses original fixed synthetic source from local_policy_go_v1.json (existing Go differential baseline) and adds two-app, one-site request. Actual JNI op7 in full host FFI, not minimal adapter-only crate. Production RustPurposePrepared.decode validates exact request, generated rule data and runtime digest; duplicate/shared UID rows generate neither app binding nor AND rule. New combination is not independently claimed as Go-executed.
2. Actual JNI nativeInit/ValidateConfig/StartEngine/StopEngine with authenticated loopback controller. Production RustPurposeReadback.verify and RustControlHttp read /configs, /rules (index/type/payload/target/disabled), /proxies (static type/flat membership), mode rule→global→rule. Wrong expected target and retired endpoint fail. No native TUN call. Test-only endpoint omits unrelated traffic ranking; Bridge and Android runtime controller seams throw, actual RustNodeShares.digestBytes compiled.
3. Actual pure Kotlin AppIdentityVerifier/AppPurposeFence with synthetic package source: unique current signer, shared/unknown UID, revoke current state, sibling, changed signer and owner unbind/stale publish. Exact JNI output and synthetic callback-result matrix privately passed to separate pinned FFI test exercising actual Guard.resolve + CompiledRuleSet over exact runtime rules. Literal native rule order and TCP/UDP Metadata matching; this is supplied synthetic metadata, not real flow capture/dispatch.

Pass only with both exact receipts; no native results are claimed yet. A source candidate is not a device VPN receipt.

## Separate minimum ARM64 Android device gate (not run)

Use isolated dedicated test Android device/emulator with minified signed TEST APKs, actual VPN consent, no real subscriptions. Two synthetic installed apps with unique UID/known test signer. Add same-signer shared UID pair on API where platform permits it; no system identity change or bypass. Controlled local HTTP/SOCKS endpoints with different synthetic route markers, reserved test domains mapped to isolated server. No public proxy endpoint or user network. Compare Go and Rust on same profile/device versions and exact artifact SHA.

- API29/31/34/35 actual ConnectivityManager owner UID, package current signer/singleton, active native rule hit and destination marker; verify TCP/UDP where endpoint supports them. API<29 unavailable (no guessing).
- Authored explicit rule before local site before verified app before original MATCH; two apps requesting same URL choose configured marker. Excluded app not pulled into VPN. Global mode does not use local app rule; back to Rule restores it. Verify native /rules order/index/disabled and /proxies type/membership; actual /connections hit must be from same captured flow/session, not constructed metadata or ready receipt.
- Shared/unknown/reused UID, changed signer, package uninstall/replace, excluded app: affected binding stops matching, valid sibling retained; generic process cache cannot supply old verified owner. VPN revoke/stop retires owner/session, stale results fail closed. OS refusing shared UID or test replacement recorded unavailable, never bypass.
- Save/restart/refresh/switch profiles/remove/reset verify real service transaction and native readback; changed credentials require reconfirm, old Go policy intact. Actual VPN and device setup only with separate user approval.
- Production availability requires actual ARM64 build, minified DEX serializer/JNI symbols, Android OS attribution/TUN consent, native readback and real flow verification. Host fixture, cross-compile and desktop Meow proof are separate evidence.

## Manual native Linux host workflow

`.github/workflows/android-purpose-cross-layer-fixture.yaml` runs only on explicit dispatch on the repository main branch, on native GitHub-hosted Linux AMD64 and ARM64. Checkout, exact public dependency downloads and locked Cargo cache preparation occur before isolation. The new loopback-only namespace's setup is privileged only on the disposable runner; privileges and inherited environment are dropped before build/tests. No fallback, APK, publish or deploy.

Prepare the local exact Maven jars before isolation with:

    python3 -B tools/fixtures/android-purpose-cross-layer/pinned_jvm.py --directory /local/pinned-jvm-jars --fetch

The same pinned manifest is verified again inside the namespace before the compiler is invoked. No host-installed kotlinc or unverified JAR is used. JDK21 and Kotlin 2.1.0 compiler (eight SHA256-pinned jars), runtime classpath (four of the ten exact total jars, including serialization 1.3.3) are explicit. The pinned Android FFI revision/tree, upstream Cargo.lock and prepared local lock are checked. No production gate or release config changes. Only both actual host receipt lines, exactly once, count as complete host fixture evidence; Android device attribution remains untested.

Dependency setup rejects incomplete/non-200 responses, byte-count mismatch and any SHA256 mismatch. Up to three fresh temporary downloads for incomplete or transient responses, with cache revalidation; no retries for HTTP 4xx denial or unapproved/excessive 3xx. The initial endpoint is always the pinned official Maven coordinate. One server-supplied HTTPS redirect may be followed only to the other documented canonical Central TLS hostname (same service), with exactly the same coordinate path, no query/fragment/credentials and port 443/default; no proactive alternate endpoint or mirror. Every final artifact must match its original SHA256, and invalid bytes are never promoted. No raw Location is logged. The two architectures continue to run independently. A bounded failure diagnostic reports only known JVM stage names, fixed exception classes and known fixture source line numbers (or native fixture line), not native/config/controller contents or raw exception messages. All 18 host JVM phases plus both exact receipts are required for success.

Official endpoint policy: https://central.sonatype.org/faq/ssl/ describes the two supported canonical TLS hosts; https://central.sonatype.org/faq/429-shared-egress/ documents their CNAME/same-service relationship. This is not a mirror fallback or an access-denial workaround. If a hosted service returns an unrelated redirect/denial, stop with a bounded fixed diagnostic; use previously verified offline inputs only when separately authorized, or wait for a legitimate service recovery.
