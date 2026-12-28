package tunnel

import (
	"context"
	"cfa/native/logging"
	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"errors"
	"fmt"
	"net"
	"syscall"
	"testing"
	"time"

	"github.com/metacubex/mihomo/component/resolver"
	"github.com/metacubex/mihomo/component/dialer"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/quic-go"
)

func TestDiagnosticUsesTypedEvidenceNotErrorText(t *testing.T) {
	for _, test := range []struct {
		err error
		kind string
		want diagnosticReason
	}{
		{fmt.Errorf("private context: %w", &net.DNSError{Name: "private.invalid", IsTimeout: true}), "tcp", probeDNSTimeout},
		{fmt.Errorf("private context: %w", resolver.ErrIPNotFound), "quic", probeDNS},
		{fmt.Errorf("private context: %w", dialer.ErrorNoIpAddress), "tcp", probeDNS},
		{fmt.Errorf("private context: %w", resolver.ErrIPVersion), "tcp", probeUnsupported},
		{fmt.Errorf("private context: %w", resolver.ErrIPv6Disabled), "quic", probeUnsupported},
		{fmt.Errorf("private context: %w", syscall.ECONNRESET), "tcp", probeReset},
		{syscall.ECONNREFUSED, "tcp", probeRefused},
		{syscall.ENETUNREACH, "quic", probeUnreachable},
		{context.Canceled, "quic", probeCanceled},
		{context.DeadlineExceeded, "quic", probeTimeout},
		{errProbeProtection, "tcp", probeProtection},
		{&quic.TransportError{ErrorCode: 0x12a}, "quic", probeTLS},
		{errors.New("certificate DNS timeout reset token=private"), "quic", probeQUIC},
		{errors.New("DNS timeout reset token=private"), "tcp", probeTCP},
	} {
		if got := classifyProbeError(test.err, test.kind); got != test.want {
			t.Errorf("unexpected reason %d (want %d)", got, test.want)
		}
	}
}

func TestProbeDiagnosticCountsDiscardedSeparately(t *testing.T) {
	b := &probeDiagnosticBatch{}
	b.record(C.AnyTLS, probeReset, false)
	b.record(C.Hysteria2, probeOK, true)
	if b.attempted != 2 || b.discarded != 1 ||
		b.counts[protocolAnyTLS][probeReset] != 1 || b.counts[protocolHy2][probeOK] != 0 {
		t.Fatal("discarded result counted as observed measurement")
	}
	if boundedDiagnosticNumber(-1) != 0 || boundedDiagnosticNumber(1000000) != 999999 {
		t.Fatal("numeric diagnostic bounds not enforced")
	}
}

func TestWebsiteDiagnosticOnlyCountsExactFreshResults(t *testing.T) {
	now := time.Unix(2000, 0)
	start := now.Add(-time.Second)
	history := map[string]C.ProxyState{
		"exact": {Alive: false, History: []C.DelayHistory{{Time: now, Delay: 0}}},
		"other": {Alive: true, History: []C.DelayHistory{{Time: now, Delay: 24}}},
		"old": {Alive: true, History: []C.DelayHistory{{Time: start.Add(-time.Second), Delay: 12}}},
	}
	if websiteDiagnosticReading(history, "exact", now, start) != websiteFailed ||
		websiteDiagnosticReading(history, "other", now, start) != websiteOK ||
		websiteDiagnosticReading(history, "old", now, start) != websiteUnknown ||
		websiteDiagnosticReading(history, "missing", now, start) != websiteUnknown {
		t.Fatal("misclassified failed, absent or old website observations")
	}
}


func TestDirectNodeReceiptUsesAdapterIdentityWithoutChangingCounts(t *testing.T) {
	logging.ClearNetworkDiagnostics()
	defer logging.ClearNetworkDiagnostics()
	base := outbound.NewBase(outbound.BaseOption{Name: "fixture-secret", Type: C.Vless})
	p := adapter.NewProxy(base)
	b := &probeDiagnosticBatch{batchID: 42}
	b.record(C.Vless, probeDNS, false)
	b.recordNode(p, probeDNS, 12*time.Millisecond)
	rows, dropped := logging.DrainNetworkDiagnostics(128)
	want := fmt.Sprintf("[APP] NETDIAG v2 kind=direct protocol=vless phase=dns result=error count=1 elapsed_ms=12 node=%016x batch=000000000000002a", p.DiagnosticNodeID())
	if dropped != 0 || len(rows) != 1 || rows[0].Message != want || p.DiagnosticNodeID() == 0 ||
		b.attempted != 1 || b.counts[protocolVless][probeDNS] != 1 {
		t.Fatal("receipt did not retain matching identity or changed aggregate count")
	}
}
