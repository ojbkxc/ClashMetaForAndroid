package tunnel

import (
	"context"
	"crypto/x509"
	"errors"
	"fmt"
	"net"
	"sync"
	"syscall"
	"time"

	"github.com/metacubex/mihomo/component/resolver"
	"github.com/metacubex/mihomo/component/dialer"
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"cfa/native/common"
	"cfa/native/logging"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/quic-go"
)

// Fixed vocabulary only. Never log or retain the actual error string, host,
// node name, address, test URL, or credentials. A direct RTT probe is not
// a proxy authentication or onward website request.
type diagnosticReason uint8

const (
	probeUnknown diagnosticReason = iota
	probeOK
	probeDNS
	probeDNSTimeout
	probeTimeout
	probeReset
	probeRefused
	probeUnreachable
	probeCanceled
	probeProtection
	probeUnsupported
	probeTLS
	probeQUIC
	probeTCP
	probeNoRTT
	probeReasonCount
)

func classifyProbeError(err error, kind string) diagnosticReason {
	if err == nil {
		return probeUnknown
	}
	if errors.Is(err, errProbeProtection) {
		return probeProtection
	}
	if errors.Is(err, context.Canceled) {
		return probeCanceled
	}
	var dns *net.DNSError
	if errors.As(err, &dns) {
		if dns.IsTimeout {
			return probeDNSTimeout
		}
		return probeDNS
	}
	// An explicit address-family policy rejection is not a failed DNS
	// transaction. In particular, IPv6-disabled is local configuration.
	if errors.Is(err, resolver.ErrIPVersion) || errors.Is(err, resolver.ErrIPv6Disabled) {
		return probeUnsupported
	}
	// Mihomo's dual-stack lookup may return an empty result without an
	// error; its dialer then fails before opening any socket.
	if errors.Is(err, resolver.ErrIPNotFound) || errors.Is(err, dialer.ErrorNoIpAddress) {
		return probeDNS
	}
	if errors.Is(err, context.DeadlineExceeded) || errors.Is(err, syscall.ETIMEDOUT) {
		return probeTimeout
	}
	var timeout net.Error
	if errors.As(err, &timeout) && timeout.Timeout() {
		return probeTimeout
	}
	if errors.Is(err, syscall.ECONNRESET) {
		return probeReset
	}
	if errors.Is(err, syscall.ECONNREFUSED) {
		return probeRefused
	}
	if errors.Is(err, syscall.ENETUNREACH) || errors.Is(err, syscall.EHOSTUNREACH) {
		return probeUnreachable
	}
	var certInvalid x509.CertificateInvalidError
	var certAuthority x509.UnknownAuthorityError
	var certHostname x509.HostnameError
	if errors.As(err, &certInvalid) || errors.As(err, &certAuthority) || errors.As(err, &certHostname) {
		return probeTLS
	}
	if kind == "quic" {
		var reset *quic.StatelessResetError
		if errors.As(err, &reset) {
			return probeReset
		}
		var transport *quic.TransportError
		// QUIC's CRYPTO_ERROR range identifies an observed TLS alert.
		if errors.As(err, &transport) && transport.ErrorCode >= 0x100 && transport.ErrorCode <= 0x1ff {
			return probeTLS
		}
		return probeQUIC
	}
	if kind == "tcp" {
		return probeTCP
	}
	return probeUnknown
}

type probeDiagnosticContextKey struct{}

func observeProbe(ctx context.Context, reason diagnosticReason) {
	if receipt, ok := ctx.Value(probeDiagnosticContextKey{}).(*diagnosticReason); ok {
		*receipt = reason
	}
}

type diagnosticProtocol uint8

const (
	protocolAnyTLS diagnosticProtocol = iota
	protocolHy2
	protocolVless
	protocolOther
	protocolCount
)

func diagnosticProtocolFor(kind C.AdapterType) diagnosticProtocol {
	switch kind {
	case C.AnyTLS:
		return protocolAnyTLS
	case C.Hysteria2:
		return protocolHy2
	case C.Vless:
		return protocolVless
	default:
		return protocolOther
	}
}

var diagnosticProtocolLabels = [protocolCount]string{"anytls", "hy2", "vless", "other"}

type probeDiagnosticBatch struct {
	batchID uint64
	mu sync.Mutex
	counts [protocolCount][probeReasonCount]int
	attempted, discarded int
 terminal diagnosticReason
}

func (b *probeDiagnosticBatch) record(kind C.AdapterType, reason diagnosticReason, discarded bool) {
	b.mu.Lock()
	defer b.mu.Unlock()
	b.attempted++
	if discarded {
		b.discarded++
		return
	}
	b.counts[diagnosticProtocolFor(kind)][reason]++
}

// Direct node receipts add exact-instance correlation without altering v1
// aggregate totals. Unscoped or unsupported adapter receipts stay aggregate-only.
func (b *probeDiagnosticBatch) recordNode(p C.Proxy, reason diagnosticReason, elapsed time.Duration) {
	if b.batchID == 0 || p == nil || reason >= probeReasonCount || common.IsSubscriptionHint(p.Name()) {
		return
	}
	exact, ok := p.(interface{ DiagnosticNodeID() uint64 })
	if !ok {
		return
	}
	label := diagnosticReasonLabels[reason]
	logging.RecordNodeDiagnostic("direct", diagnosticProtocolLabels[diagnosticProtocolFor(p.Type())], label.phase,
		label.result, elapsed.Milliseconds(), exact.DiagnosticNodeID(), b.batchID)
}

type diagnosticLabel struct {
	phase, result string
}

var diagnosticReasonLabels = [probeReasonCount]diagnosticLabel{
	probeUnknown: {"probe", "unknown"},
	probeOK: {"probe", "ok"},
	probeDNS: {"dns", "error"},
	probeDNSTimeout: {"dns", "timeout"},
	probeTimeout: {"probe", "timeout"},
	probeReset: {"probe", "reset"},
	probeRefused: {"probe", "refused"},
	probeUnreachable: {"probe", "unreachable"},
	probeCanceled: {"probe", "canceled"},
	probeProtection: {"probe", "protection"},
	probeUnsupported: {"probe", "unsupported"},
	probeTLS: {"tls", "error"},
	probeQUIC: {"quic", "error"},
	probeTCP: {"tcp", "error"},
	probeNoRTT: {"probe", "no_rtt"},
}

func boundedDiagnosticNumber(v int64) int64 {
	if v < 0 {
		return 0
	}
	if v > 999999 {
		return 999999
	}
	return v
}

// Only call with fixed enum labels; numeric counts are bounded. Never accept
// arbitrary strings from the engine or errors as labels.
func writeNetworkDiagnostic(kind, protocol, phase, result string, count int, elapsed time.Duration) {
	logging.RecordNetworkDiagnostic(fmt.Sprintf("[APP] NETDIAG v1 kind=%s protocol=%s phase=%s result=%s count=%d elapsed_ms=%d",
		kind, protocol, phase, result, boundedDiagnosticNumber(int64(count)), boundedDiagnosticNumber(elapsed.Milliseconds())))
}

func probeBatchStatus(err error) string {
	switch {
	case err == nil:
		return "complete"
	case errors.Is(err, errNodeBusy):
		return "busy"
	case errors.Is(err, errNodeRecent):
		return "recent"
	case errors.Is(err, errNodeUnavailable):
		return "unavailable_or_changed"
	default:
		return "unknown"
	}
}

func (b *probeDiagnosticBatch) log(start time.Time, candidates, eligible, planned int, err error) {
	elapsed := time.Since(start)
	writeNetworkDiagnostic("direct", "all", "batch", probeBatchStatus(err), 1, elapsed)
	for _, item := range []struct { result string; count int }{
		{"candidates", candidates}, {"eligible", eligible}, {"planned", planned},
		{"attempted", b.attempted}, {"discarded", b.discarded},
	} {
		writeNetworkDiagnostic("direct", "all", "batch", item.result, item.count, elapsed)
	}
	if b.terminal == probeTimeout || b.terminal == probeCanceled {
		writeNetworkDiagnostic("direct", "all", "batch", diagnosticReasonLabels[b.terminal].result, 1, elapsed)
	}
	for protocol, counts := range b.counts {
		for reason, count := range counts {
			if count == 0 {
				continue
			}
			label := diagnosticReasonLabels[reason]
			writeNetworkDiagnostic("direct", diagnosticProtocolLabels[protocol], label.phase, label.result, count, elapsed)
		}
	}
}

// Count only observed recent results of the exact group URL; an absent
// result may be due to provider scheduling, a different URL, or an unknown
// error. The engine exposes no reliable reason at this layer.
type websiteDiagnosticResult uint8

const (
	websiteUnknown websiteDiagnosticResult = iota
	websiteOK
	websiteFailed
	websiteResultCount
)

func websiteDiagnosticReading(histories map[string]C.ProxyState, url string, now, started time.Time) websiteDiagnosticResult {
	ms, ttl, failed := routeTestReading(histories, url, now, started)
	if failed && ttl > 0 {
		return websiteFailed
	}
	if ms > 0 && ms < unknownDisplayDelay && ttl > 0 {
		return websiteOK
	}
	return websiteUnknown
}

func logWebsiteDiagnostic(g outboundgroup.ProxyGroup, gen uint64, started time.Time, current func() bool) {
	const maxMembers = 256
	nodes.mu.Lock()
	scope := nodeScope{gen: gen, pathSince: nodes.pathSince}
	nodes.mu.Unlock()
	if !current() || !nodes.routeHistoryCurrent(scope) {
		return
	}
	url := groupDelayURL(g)
	cutoff := started
	if scope.pathSince.After(cutoff) {
		cutoff = scope.pathSince
	}
	var counts [protocolCount][websiteResultCount]int
	seen := make(map[C.Proxy]bool)
	for _, p := range g.Proxies() {
		if len(seen) >= maxMembers {
			break
		}
		if p == nil || seen[p] || common.IsSubscriptionHint(p.Name()) {
			continue
		}
		switch p.Type() {
		case C.Direct, C.Reject, C.RejectDrop, C.Compatible, C.Pass, C.PassRule, C.Rematch, C.Dns,
			C.Relay, C.Selector, C.Fallback, C.URLTest, C.LoadBalance:
			continue
		}
		seen[p] = true
		r := websiteUnknown
		if url != "" {
			histories := p.ExtraDelayHistories()
			r = websiteDiagnosticReading(histories, url, time.Now(), cutoff)
		}
		counts[diagnosticProtocolFor(p.Type())][r]++
	}
	if !current() || !nodes.routeHistoryCurrent(scope) {
		return
	}
	elapsed := time.Since(started)
	writeNetworkDiagnostic("health", "all", "website", "sampled", len(seen), elapsed)
	labels := [websiteResultCount]string{"unknown", "ok", "failed"}
	for protocol, results := range counts {
		for result, count := range results {
			if count > 0 {
				writeNetworkDiagnostic("health", diagnosticProtocolLabels[protocol], "website", labels[result], count, elapsed)
			}
		}
	}
}
