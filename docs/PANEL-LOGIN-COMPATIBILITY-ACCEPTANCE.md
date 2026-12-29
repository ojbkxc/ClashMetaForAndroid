# Login compatibility acceptance

The account page has a conservative WebView feature boundary. If the installed WebView cannot provide isolated profiles or an origin-bound message listener, do not relax either security control; allow explicit first-party native login using the existing reviewed frontend/API pair. An external browser/manual HTTPS subscription import remains independent of account login. No network-core, routing, package identity, update, or release changes belong to this fix.

## Security and recovery invariants

- A native credential POST uses only the configured canonical HTTPS API endpoint bound to the selected frontend, after an explicit submit. Anonymous health probing may select a frontend **before** credentials are entered, but a password or token must never be retried automatically, redirected, or forwarded to another origin. An unsupported API, HTML/challenge, rate limit or authentication failure is not permission to bypass a server control.
- Treat any returned authorization value as a candidate. Require a bounded, correctly structured JSON response, authenticated user-info verification, and confirmation of the expected account. Wrong/absent identity, malformed data, non-success status, TLS errors and cancellation must not establish a session. Keep the password and token out of exception text, logs, telemetry, screenshots, saved-state fields and plaintext preferences.
- Modern WebView login retains both profile isolation and origin/main-frame message restrictions. A missing feature, unavailable provider or profile setup/bridge initialization failure cannot invoke an insecure JavaScript interface or reuse the default WebView profile for credentials. Never claim an old WebView update is required when the actual issue is transient initialization/storage; display actionable alternatives.
- A login operation captures the current identity/revision and must compare and commit under the same ownership boundary. A newer successful login or sign-out wins over a delayed candidate; screen stop/destroy, navigation, cancellation and replaced browser identity must not permit stale account changes. Native and modern candidates share these rules. A successful native login returns the confirmed session to the app, not a fabricated WebView session. An unavailable secure store is process-local only; do not fall back to plaintext persistence.
- Subscription import/sync occurs only after verified session commit on the exact same identity. Subscription fetch/validation failure must not report success for import or discard a valid previous profile. Login success is not proof of subscription installation.
- Signing out from either flow clears only the current owned identity. Previously retired cookies/storage must not reactivate a signed-out account; stale windows cannot clear a newly committed account.

## Automated regression and device matrix

Use synthetic fixture accounts and a mocked HTTPS endpoint; no real subscription tokens, account passwords or production authentication attempts.

| Scenario | Required observation |
|---|---|
| Both features supported; valid private profile | Existing modern WebView path works; no automatic native credential POST |
| Missing `MULTI_PROFILE` only | No page load into a default jar; clear native login action |
| Missing `WEB_MESSAGE_LISTENER` only | No unsafe bridge or automatic use of stored web credentials; clear native login action |
| Neither feature supported; provider missing/disabled; profile storage or initialization fails | No crash; native login/host browser options remain understandable; failure reason accurate |
| Native bad password, unavailable endpoint, HTTP 429, 3xx, 4xx/5xx, HTML/non-JSON, oversized/truncated JSON; CAPTCHA/challenge | Explicit bounded failure, no session mutation, no follow/retry/credential forwarding; browser alternative only when chosen |
| Candidate returned, user-info mismatch or invalid bearer | No session mutation, no subscription binding or success result |
| Valid native response and user-info verification | Exactly one native session commit; no password persistence; existing subscription sync and account binding continue |
| Double-tap, Cancel during POST or verification, back, activity stop/destroy/rotate | No duplicate requests/late session overwrite; password is not saved in state |
| Native A delayed; modern B commits; A finishes (and reverse order); same token returned for newer revision | Old revision cannot overwrite B |
| Old account window signs out while another has committed | New account remains signed in |
| Secure store unavailable/old Android | No plaintext credential fallback; restart behavior explicitly verified |
| Native login then return to Home then account screen | Shows real current session; unsupported WebView remains optional; explicit sign-out works |
| Successful login but subscription fetch/import fails | Confirmed account remains valid; actual subscription failure visible, previous valid profile preserved |
| 320/360/393/412 dp, 1.0/1.3/1.5 font scale, dark/light and landscape, IME visible | Email/password and action controls remain usable; state/error messages readable; secrets not captured in screenshot or recent tasks |

Run `NativePanelLoginTest`, `NativePanelLoginInputTest`, `PanelIsolationInitializerTest`, `PanelSessionOwnershipConcurrencyTest`, `PanelAccountBindingTest`, `AccountWebViewDiagnosticsTest` and `PanelWebFallbackDesignTest` alongside the existing `PanelLoginGateTest`, `PanelEndpointsTest`, `PanelHttpTest`, `PanelHealthTest`, `SessionCipherTest`, `VerifiedBalanceTest`, and full Android ARM64 Debug CI. Tests against JVM model/source contracts are not actual Android UI, WebView feature, TLS/device, or secure-storage instrumentation. Register any unverified device cases as pending rather than reporting all phones supported. No real-account sign-in or release is performed during this review.
