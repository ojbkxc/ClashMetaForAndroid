# Optional native inert browser viewer: Linux GUI acceptance fixture

The separate manual workflow `optional-browser-inert-gui-check.yaml` runs only
on the named repository's main on a hosted Linux x86_64 runner. It builds only
the source-built inert preview executable from the locked crate; it does not
download/extract/execute a signed browser-viewer candidate archive or the origin
viewer. Signed candidate review remains nonlaunchable, and this fixture is not
a runtime release approval or a production host.

Acceptance requires a fresh network namespace with only loopback and no route,
an unprivileged clean private home, private XDG dirs, D-Bus and Xvfb plus
Openbox. The native binary must reject a piped confirmation, wait for an exact
local PTY confirmation, reject NO without showing a window, then open precisely
one owned native window after synthetic PREVIEW input. Actual image capture
and OCR must find multiple expected bundled-document strings, not only the
window title. Normal WM close must return process exit zero, the window must
disappear, and observed descendants (PID and start time) must drain. The
isolated display/session and fixture directory must then disappear. Any
forced cleanup fails the job. No screenshot pixels, user data, keys, archive,
or executable are uploaded; only a digest and fixed receipt strings are logged.

The synthetic PTY is testing the confirmation gate, not a real user granting
a production operation. This proves neither a total OS browser sandbox nor
complete filesystem cleanup outside the fixture-owned directory. It does not
test remote navigation, origin viewer cross-origin requests, supported proxy
scope, management data, OS code signing, user installation, Android, or browser
extensions. The base APK/runtime and viewer source are unchanged.

Linux ARM64 GUI requires an independent native GUI run; Windows/macOS require
their actual interactive session, OS system WebView, accessibility/rendering,
graceful close and storage cleanup evidence. Compile evidence on those
platforms is not GUI acceptance. No TLS/GUI sandbox disable is allowed merely
to make the test pass. A virtual display is a real engine test, not a user's
physical desktop. Until this manual workflow runs successfully this remains
an unverified test candidate.
