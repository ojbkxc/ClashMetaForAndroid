# Optional fixture credential authorization seam

This is **not an operating-system keychain, managed real vault, or production
AIGX connection**. The only value is a public fictitious fixture key hard-coded
inside the private strict TLS sender. No API takes real secret bytes. No
account login, secret-service lookup, disk key file, environment variable,
plaintext persistence, shell/CLI invocation, or real endpoint is supported.
The default crate still has zero selected dependencies and no transport.
The native connector still rejects `ExecutionClass::VerifiedHttps`; a
loopback fixture never mints this capability or a native control proposal.

The existing shared `VaultBinding` remains the sole account/credential
identity/revision record. A fixture vault fixes the entire
`GatewayProfile` (identity, gateway revision, origin, model, account and key
revisions), an exact loopback numeric peer and the existing monotonic fixture
clock. Caller supplies no arbitrary endpoint, model or headers. A new
`FixtureCredentialVault::approve_fixture_once` takes the existing exact
*synthetic* ReviewPreview and a deadline no later than that preview. It is an
explicit extra fixture authorization, **not** an authenticated UI approval.
The connector still requires its separately confirmed current host capture.
The one-use lease checks that dispatch's cancellation object is the actual
same preview's object, not just equal caller-supplied IDs. The private
ApprovedRequest matches the entire gateway and the strict method/body/limit
gate. No secret value or token address leaves the trusted sender; errors and
Debug are coarse and redacted.

## Single-use and revocation

One outstanding grant per fixture vault; bounded 128 retired review IDs
per instance, no automatic regrant. Pending grant is neither a connection
proof nor a send receipt. A different preview cannot consume it even if a
second connector reused the same review ID. An expired grant may be replaced
only by a distinct review; a dropped old grant never clears a newer one.
The fixture owner must remain alive; owner drop closes authority.
Account/key/gateway changes require a new fixture vault and new approval;
the old vault must be revoked or dropped, never silently reused.

Only after actual validated local TLS (configured test certificate chain,
original synthetic DNS SAN/SNI, TLS1.3, negotiated HTTP/1.1, actual numeric
peer), exact current one-use grant and connector cancellation/deadline are
rechecked. The grant is consumed before the private TLS writer stages the
fixed Authorization header. The mutex serializes explicit revocation with
each nonblocking TLS write step, and is never held over connect, waiting,
response I/O or guest callbacks. No plaintext key getter. Every attempted
callback retires the grant, independent of success, rejection or uncertainty.
After revoke/expiry/cancellation, further writes or accepted response are
rejected at the next fence. No retry or fallback; already accepted bytes
cannot be recalled and cancellation is not a guarantee of no billing.
This is not memory-erasure or process-isolation assurance for real secrets.

## Production remains unavailable

Do not wire this fixture authorization to real secret storage or convert it
to a VerifiedHttps adapter. Linux host needs an explicitly provisioned
supported secure secret authority (e.g. a verified user-session Secret
Service); the current validation environment had no verified unlocked
secret-service/keyring session. Headless hosts without such an authority
remain Unavailable, not a plaintext-file fallback. Desktop/mobile adapters
must use actual platform-backed secret storage. No key discovery, import or
network call is needed for this fixture.

A future vetted real adapter needs genuine operator UI/host grant and
separate disclosure review; the existing account/key opaque references and
monotonic native owner/revision/expiry fences; actual platform vault
authenticated readback and atomic revision fence at send; the independently
reviewed DNS/route/peer policy; real TLS hostname/chain/expiry checks;
bounded direct write, cancellation and consumed receipts. Credential
material must be obtained only after those checks, from that verified vault
and scoped to the exact internal authenticated sender. Minimize temporary
plaintext copies, use vetted secret-memory handling, never raw key output
to guest/UI/logs/receipts, no reusable permission token. Platform vault
access and sealed actual HTTPS proof have not been implemented or tested.
