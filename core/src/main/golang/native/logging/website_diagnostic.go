package logging

import (
	"fmt"

	"cfa/native/common"

	"github.com/metacubex/mihomo/adapter"
	C "github.com/metacubex/mihomo/constant"
)

func init() {
	adapter.SetURLTestObserver(recordWebsiteDiagnostic)
}

// The hook receives a transient proxy reference only to identify its
// protocol and exclude built-in/group/subscription metadata entries.
// No reference, name, endpoint, URL or error is retained. The proxy itself
// owns an opaque random ID shared with direct measurements.
func recordWebsiteDiagnostic(p *adapter.Proxy, sample adapter.URLTestObservation) {
	if p == nil || common.IsSubscriptionHint(p.Name()) {
		return
	}
	var protocol string
	switch p.Type() {
	case C.AnyTLS:
		protocol = "anytls"
	case C.Hysteria2:
		protocol = "hy2"
	case C.Vless:
		protocol = "vless"
	case C.Direct, C.Reject, C.RejectDrop, C.Compatible, C.Pass, C.PassRule, C.Rematch, C.Dns,
		C.Relay, C.Selector, C.Fallback, C.URLTest, C.LoadBalance:
		return
	default:
		protocol = "other"
	}

	// Explicitly allow only the observations produced by the pinned hook.
	// In particular a request failure is not evidence of failed VLESS
	// authentication, and a status mismatch is an actual HTTP response.
	switch sample.Phase {
	case "website_prepare", "website_dial", "website_request":
		switch sample.Result {
		case "timeout", "canceled", "certificate", "reset", "refused", "unreachable", "eof", "error", "dns", "dns_timeout", "dns_no_address", "ip_policy", "quic_reset", "quic_transport", "tls_alert", "reality_auth":
		default:
			return
		}
	case "website_response":
		switch sample.Result {
		case "ok", "status_mismatch", "error":
		default:
			return
		}
	default:
		return
	}

	elapsed := sample.Elapsed.Milliseconds()
	if elapsed < 0 {
		elapsed = 0
	} else if elapsed > 999999 {
		elapsed = 999999
	}
	if node := p.DiagnosticNodeID(); node != 0 {
		RecordNodeDiagnostic("health", protocol, sample.Phase, sample.Result, elapsed, node, sample.BatchID)
		return
	}
	RecordNetworkDiagnostic(fmt.Sprintf("[APP] NETDIAG v1 kind=health protocol=%s phase=%s result=%s count=1 elapsed_ms=%d",
		protocol, sample.Phase, sample.Result, elapsed))
}
