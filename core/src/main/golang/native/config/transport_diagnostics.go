package config

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"io"
	"net"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/metacubex/mihomo/common/mobiletrace"
	"github.com/metacubex/mihomo/component/dialer"
	"github.com/metacubex/mihomo/component/resolver"
	tlsClient "github.com/metacubex/mihomo/component/tls"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/quic-go"
	coreTLS "github.com/metacubex/tls"
	coreUTLS "github.com/metacubex/utls"
)

type setupOperation int

const (
	setupTCP setupOperation = iota
	setupUDP
	setupWait
	setupOpen
	setupQuic
	setupConnect
	setupTLS
	setupReuse
	setupReopen
	setupReality
	setupStream
	setupOperationCount
)

type setupReason int

const (
	setupHandoff setupReason = iota
	setupReopenFailed
	setupCancelled
	setupTimeout
	setupCertificate
	setupDNS
	setupReset
	setupRefused
	setupUnreachable
	setupClosed
	setupEOF
	setupUnknown
	setupOK
	setupTLSAlert
	setupRealityAuth
	setupReasonCount
)

var operationNames = [...]string{"tcp_setup", "udp_setup", "quic_wait", "hy_open", "quic_dial", "connect", "tls", "reuse", "reopen", "reality", "stream"}
var reasonNames = [...]string{"handoff", "reopen_failed", "cancelled", "timeout", "certificate", "dns", "reset", "refused", "unreachable", "closed", "eof", "unknown", "ok", "tls_alert", "reality_auth"}
var protocolNames = [...]string{"anytls", "hy2", "vless"}

type setupOutcomeBucket struct {
	count atomic.Uint64
	maxMillis atomic.Uint64
}

type transportDiagnostics struct {
	buckets [len(protocolNames)][setupOperationCount][setupReasonCount]setupOutcomeBucket
}

var setupFailures atomic.Pointer[transportDiagnostics]

func init() {
	setupFailures.Store(new(transportDiagnostics))
}

// ClearMobileTransportDiagnostics discards the old diagnostic generation.
// Existing dials and clients are untouched. A concurrent record using the
// old generation cannot repopulate the new counters.
func ClearMobileTransportDiagnostics() {
	setupFailures.Store(new(transportDiagnostics))
}

// Classify only wrapper sentinels and typed errors. Some upstream adapters
// flatten errors into strings, so their exact phase is not recoverable.
// Never infer a category from Error() or claim transport authentication,
// packet loss, server behavior, or a particular network interference cause.
func classifySetupFailure(err error) setupReason {
	switch {
	case errors.Is(err, errPathChanged):
		return setupHandoff
	case errors.Is(err, errReopenTransport):
		return setupReopenFailed
	case errors.Is(err, context.Canceled):
		return setupCancelled
	case errors.Is(err, context.DeadlineExceeded), errors.Is(err, syscall.ETIMEDOUT):
		return setupTimeout
	case errors.Is(err, tlsClient.ErrRealityAuthentication):
		return setupRealityAuth
	}
	var verification *tls.CertificateVerificationError
	// The pinned core uses separate tls and utls packages. Their error
	// types are not interchangeable with the standard-library TLS type.
	var coreVerification *coreTLS.CertificateVerificationError
	var coreUVerification *coreUTLS.CertificateVerificationError
	var unknownAuthority x509.UnknownAuthorityError
	var hostname x509.HostnameError
	var invalidCert x509.CertificateInvalidError
	if errors.As(err, &verification) || errors.As(err, &coreVerification) ||
		errors.As(err, &coreUVerification) || errors.As(err, &unknownAuthority) ||
		errors.As(err, &hostname) || errors.As(err, &invalidCert) {
		return setupCertificate
	}
	// QUIC TransportError can also match net.ErrClosed via Is; preserve the
	// more specific typed category before generic socket-closure checks.
	var tlsAlert coreTLS.AlertError
	var utlsAlert coreUTLS.AlertError
	if errors.As(err, &tlsAlert) || errors.As(err, &utlsAlert) {
		return setupTLSAlert
	}
	// A QUIC CRYPTO_ERROR contains a TLS alert code. A plain transport
	// error, code outside that range, or string resembling an alert is not
	// sufficient evidence of a TLS-stage error.
	var transport *quic.TransportError
	if errors.As(err, &transport) {
		if transport.ErrorCode >= 0x100 && transport.ErrorCode <= 0x1ff {
			return setupTLSAlert
		}
		return setupUnknown
	}
	var dns *net.DNSError
	if errors.As(err, &dns) || errors.Is(err, resolver.ErrIPNotFound) || errors.Is(err, dialer.ErrorNoIpAddress) {
		return setupDNS
	}
	switch {
	case errors.Is(err, syscall.ECONNRESET):
		return setupReset
	case errors.Is(err, syscall.ECONNREFUSED):
		return setupRefused
	case errors.Is(err, syscall.ENETUNREACH), errors.Is(err, syscall.EHOSTUNREACH), errors.Is(err, syscall.ENETDOWN):
		return setupUnreachable
	case errors.Is(err, io.ErrClosedPipe), errors.Is(err, net.ErrClosed):
		return setupClosed
	case errors.Is(err, io.EOF), errors.Is(err, io.ErrUnexpectedEOF):
		return setupEOF
	}
	// net.Error.Timeout is typed; some QUIC implementations use custom
	// timeout types without wrapping a context or syscall sentinel.
	var network net.Error
	if errors.As(err, &network) && network.Timeout() {
		return setupTimeout
	}
	return setupUnknown
}

func setupProtocol(kind C.AdapterType) int {
	switch kind {
	case C.AnyTLS:
		return 0
	case C.Hysteria2:
		return 1
	case C.Vless:
		return 2
	default:
		return -1
	}
}

// Stage measurements are sub-operations of a dial. They must not be
// added to the outer setup totals. No raw error or endpoint is retained.
func (d *transportDiagnostics) ObserveStage(stage mobiletrace.Stage, elapsed time.Duration, err error) {
	switch stage {
	case mobiletrace.Hy2Dial:
		d.record(C.Hysteria2, setupQuic, err, elapsed)
	case mobiletrace.AnyConnect:
		d.record(C.AnyTLS, setupConnect, err, elapsed)
	case mobiletrace.AnyTLS:
		d.record(C.AnyTLS, setupTLS, err, elapsed)
	case mobiletrace.AnyReuse:
		d.record(C.AnyTLS, setupReuse, err, elapsed)
	case mobiletrace.AnyReopen:
		d.record(C.AnyTLS, setupReopen, err, elapsed)
	case mobiletrace.VlessConnect:
		d.record(C.Vless, setupConnect, err, elapsed)
	case mobiletrace.VlessTLS:
		d.record(C.Vless, setupTLS, err, elapsed)
	case mobiletrace.VlessReality:
		d.record(C.Vless, setupReality, err, elapsed)
	case mobiletrace.VlessStream:
		d.record(C.Vless, setupStream, err, elapsed)
	}
}

const maxDiagnosticNumber uint64 = 999999

func diagnosticNumber(n uint64) uint64 {
	if n > maxDiagnosticNumber { return maxDiagnosticNumber }
	return n
}

func (d *transportDiagnostics) record(kind C.AdapterType, op setupOperation, err error, elapsed time.Duration) {
	p := setupProtocol(kind)
	if p < 0 { return }
	reason := setupOK
	if err != nil {
		reason = classifySetupFailure(err)
	}
	bucket := &d.buckets[p][op][reason]
	// A cumulative process-lifetime count and maximum elapsed setup time.
	// An ok records only an adapter setup returning without error on the
	// accepted path, not an authenticated server response nor website access.
	// Independent atomics can be read during concurrent updates, so this is
	// a diagnostic snapshot, not a transaction or a latency distribution.
	millis := uint64(0)
	if elapsed > 0 { millis = diagnosticNumber(uint64(elapsed.Milliseconds())) }
	for old := bucket.maxMillis.Load(); millis > old; old = bucket.maxMillis.Load() {
		if bucket.maxMillis.CompareAndSwap(old, millis) { break }
	}
	bucket.count.Add(1)
}

// SnapshotMobileTransportDiagnostics is used by a user-initiated diagnostic
// capture, never by the per-dial logging path. The fixed number of buckets
// and finite labels ensure an error cannot add an arbitrary key or payload.
// Empty outcome buckets are omitted. Coverage is a live gauge for the
// currently registered static wrappers, not a process-lifetime count. A
// zero gauge does not establish a lack of configured or usable nodes:
// provider-owned and other unsupported adapters are not instrumented here.
// No host, IP, account, node or error text.
func SnapshotMobileTransportDiagnostics() []string {
	lines := setupFailures.Load().snapshot()
	return append(lines, snapshotTransportCoverage(installedTransports.Load())...)
}

func snapshotTransportCoverage(profile *mobileProfile) []string {
	var counts, skipped [len(protocolNames)]uint64
	if profile != nil {
		for _, client := range profile.clients {
			if client == nil {
				continue
			}
			if protocol := setupProtocol(client.diagnosticKind); protocol >= 0 {
				counts[protocol]++
				if client.skipVerify { skipped[protocol]++ }
			}
		}
	}

	// Include zeros, including after loading the default profile. Otherwise
	// changed-row reporting could retain an earlier nonzero coverage gauge.
	lines := make([]string, 0, len(protocolNames))
	for i, protocol := range protocolNames {
		lines = append(lines, fmt.Sprintf("[APP] NETDIAG v1 kind=transport protocol=%s phase=coverage result=wrapped_static count=%d elapsed_ms=0",
			protocol, diagnosticNumber(counts[i])))
		if protocol == "anytls" || protocol == "hy2" {
			lines = append(lines, fmt.Sprintf("[APP] NETDIAG v1 kind=transport protocol=%s phase=coverage result=skip_verify count=%d elapsed_ms=0",
				protocol, diagnosticNumber(skipped[i])))
		}
	}
	return lines
}

func (d *transportDiagnostics) snapshot() []string {
	var lines []string
	for p, protocol := range protocolNames {
		for op, phase := range operationNames {
			for r, result := range reasonNames {
				b := &d.buckets[p][op][r]
				count := diagnosticNumber(b.count.Load())
				if count == 0 { continue }
				lines = append(lines, fmt.Sprintf("[APP] NETDIAG v1 kind=transport protocol=%s phase=%s result=%s count=%d elapsed_ms=%d",
					protocol, phase, result, count, diagnosticNumber(b.maxMillis.Load())))
			}
		}
	}
	return lines
}
