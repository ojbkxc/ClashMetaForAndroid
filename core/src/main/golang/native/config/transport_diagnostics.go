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

	C "github.com/metacubex/mihomo/constant"
)

type setupOperation int

const (
	setupTCP setupOperation = iota
	setupUDP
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
	setupReasonCount
)

var operationNames = [...]string{"tcp_setup", "udp_setup"}
var reasonNames = [...]string{"handoff", "reopen_failed", "cancelled", "timeout", "certificate", "dns", "reset", "refused", "unreachable", "closed", "eof", "unknown"}
var protocolNames = [...]string{"anytls", "hy2", "vless"}

type setupFailureBucket struct {
	count atomic.Uint64
	maxMillis atomic.Uint64
}

type transportDiagnostics struct {
	buckets [len(protocolNames)][setupOperationCount][setupReasonCount]setupFailureBucket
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
	case errors.Is(err, context.DeadlineExceeded):
		return setupTimeout
	}
	var verification *tls.CertificateVerificationError
	var unknownAuthority x509.UnknownAuthorityError
	var hostname x509.HostnameError
	var invalidCert x509.CertificateInvalidError
	if errors.As(err, &verification) || errors.As(err, &unknownAuthority) ||
		errors.As(err, &hostname) || errors.As(err, &invalidCert) {
		return setupCertificate
	}
	var dns *net.DNSError
	if errors.As(err, &dns) {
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

const maxDiagnosticNumber uint64 = 999999

func diagnosticNumber(n uint64) uint64 {
	if n > maxDiagnosticNumber { return maxDiagnosticNumber }
	return n
}

func (d *transportDiagnostics) record(kind C.AdapterType, op setupOperation, err error, elapsed time.Duration) {
	p := setupProtocol(kind)
	if p < 0 || err == nil { return }
	bucket := &d.buckets[p][op][classifySetupFailure(err)]
	// A cumulative process-lifetime count and maximum elapsed setup time;
	// independent atomics can be read during concurrent updates, so this is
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
// Empty buckets are omitted. No host, IP, account, node or error text.
func SnapshotMobileTransportDiagnostics() []string {
	return setupFailures.Load().snapshot()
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
