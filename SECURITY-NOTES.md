# Android account and update security

- Login/API and newly downloaded subscriptions require HTTPS. Panel credentials are associated with the exact verified origin; automatic retries must never copy a credential to a different origin. HTTPS certificate failures are not bypassed.
- On Android 7+ the app network security policy trusts system certificate authorities, not user-installed interception certificates. It does not claim to protect a modified/rooted operating system, a compromised panel or a malicious system CA. Android 5/6 have older platform trust behavior. Network operators can still observe connection metadata, timing, and size.
- Native panel credentials are encrypted with an Android Keystore AES-GCM key on devices supporting it (Android 6+). If the keystore is unavailable, the credentials remain in memory, not in plaintext preferences. Legacy unbound native credentials must be obtained again through first-party sign-in. Previously installed subscriptions are not deleted by this migration.
- Android backup and device transfer exclude application data, including subscription files and database, credentials, and diagnostic logs. In-place signed app updates retain installed subscriptions. Device loss/reinstallation may require signing in or importing again.
- The built-in stable updater accepts only this repository's exact ARM64 APK and checksum, checks the package, signing identity, version and checksum, and requires Android's normal installer interaction. A version notice does not authorize installation or prove a download is usable; unreachable or unverifiable updates do not permanently lock offline users out.
- Real Android acceptance must cover fresh install, signed upgrade from v2.0.2, old unbound session relogin, WebView origin restrictions, rejected interception CA, offline/recovery, quick tile/shortcut start, Wi-Fi↔mobile, sleep/wake and actual proxy node RTT. Pure JVM/Go fixtures are not a substitute for these devices.

For older WebView engines that cannot provide isolated browser profiles and verified main-frame origin messages, the built-in panel offers browser access and manual HTTPS subscription import; it does not downgrade to a frame-wide native credential bridge. Verify the actual deployed panel assets and supported WebView versions before promoting the build.

## APK size

The verified v2.0.3 ARM64 release is 23,363,655 bytes. The already-stripped native library accounts for 14.25 MiB compressed, and the two built-in, offline rule databases account for 5.31 MiB. R8, resource shrinking and ARM64-only packaging are already enabled. Each workflow now reports the actual APK by component; >10% growth against that baseline is a review warning, not a reason to remove required protocols or offline data.

## Routing and panel recovery

Rule and Global modes are explicitly distinct, with a confirmed engine readback. The purpose picker only navigates to real selectable groups from the installed profile, including recognized Google, AI and media group names; those names are **not** proof of rule coverage. The original rule order and user DNS/direct/LAN policies are retained. The Geo databases are prepared before configuration validation/load and replaced atomically; existing nonempty custom databases are preserved.

A panel's 200 HTML or invalid JSON response is an error, not a healthy API. New sign-in may probe configured origins anonymously with a short timeout and requires a valid JSON data envelope. Authenticated requests stay bound to their issuing HTTPS origin; no credential crosses to a fallback. The old persisted failover choice is ignored, existing installed subscriptions remain usable, and automatic account refresh backs off after a failure. Actual deployment availability and a full real account login remain device/server acceptance checks.
