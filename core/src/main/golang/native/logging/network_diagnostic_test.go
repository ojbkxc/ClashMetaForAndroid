package logging

import (
	"fmt"
	"testing"
)

func TestFixedNetworkDiagnosticQueueBoundsReplayAndClear(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	for i := 0; i < maxNetworkDiagnostics+2; i++ {
		networkDiagnostics.append(NetworkDiagnostic{
			fmt.Sprintf("[APP] NETDIAG v1 kind=direct protocol=anytls phase=probe result=ok count=%d elapsed_ms=1", i),
			int64(i),
		})
	}
	networkDiagnostics.append(NetworkDiagnostic{"[APP] NETDIAG v1 kind=direct protocol=secret.invalid phase=probe result=ok count=1 elapsed_ms=2", 1})
	networkDiagnostics.append(NetworkDiagnostic{"[APP] NETDIAG v1 kind=dns protocol=all phase=reset result=dispatched count=1 elapsed_ms=2 PRIVATE", 1})
	rows, dropped := DrainNetworkDiagnostics(3)
	if dropped != 2 || len(rows) != 3 || rows[0].TimeMillis != 2 {
		t.Fatal("bounded queue accepted invalid row or lost FIFO ordering")
	}
	RequeueNetworkDiagnostics(rows[1:], dropped)
	replayed, lost := DrainNetworkDiagnostics(2)
	if lost != 2 || len(replayed) != 2 || replayed[0] != rows[1] || replayed[1] != rows[2] {
		t.Fatal("unaccepted rows not restored in order")
	}
	ClearNetworkDiagnostics()
	if rest, lost := DrainNetworkDiagnostics(128); len(rest) != 0 || lost != 0 {
		t.Fatal("cleared summaries reappeared")
	}
}

func TestWebsiteTerminalDiagnosticAllowlist(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	phases := []string{"website_dial", "website_prepare", "website_request"}
	results := []string{"timeout", "canceled", "certificate", "reset", "refused", "unreachable", "eof", "error", "dns", "dns_timeout", "dns_no_address", "ip_policy", "quic_reset", "quic_transport", "tls_alert"}
	const prefix = "[APP] NETDIAG v1 kind=health protocol=vless phase="
	for _, phase := range phases {
		for _, result := range results {
			RecordNetworkDiagnostic(fmt.Sprintf("%s%s result=%s count=1 elapsed_ms=15", prefix, phase, result))
		}
	}
	for _, result := range []string{"ok", "status_mismatch", "error"} {
		RecordNetworkDiagnostic(fmt.Sprintf("%swebsite_response result=%s count=1 elapsed_ms=15", prefix, result))
	}
	for _, invalid := range []string{
		prefix+"website_response result=timeout count=1 elapsed_ms=1",
		prefix+"website_dial result=status_mismatch count=1 elapsed_ms=1",
		prefix+"website_second_request result=error count=1 elapsed_ms=1",
		prefix+"website_dial result=secret count=1 elapsed_ms=1",
		prefix+"website_response result=status_mismatch count=2 elapsed_ms=1",
		prefix+"website_prepare result=error count=1 elapsed_ms=1000000",
		prefix+"website_request result=error count=1 elapsed_ms=1 secret",
		"[APP] NETDIAG v1 kind=dns protocol=vless phase=website_request result=error count=1 elapsed_ms=1",
		"[APP] NETDIAG v1 kind=health protocol=all phase=website_request result=error count=1 elapsed_ms=1",
	} {
		RecordNetworkDiagnostic(invalid)
	}
	rows, dropped := DrainNetworkDiagnostics(maxNetworkDiagnostics)
	if len(rows) != len(phases)*len(results)+3 || dropped != 0 {
		t.Fatal("terminal schema failed to retain only fixed observations", len(rows), dropped)
	}
}
