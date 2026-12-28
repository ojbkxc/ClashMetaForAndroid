package config

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"net"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	C "github.com/metacubex/mihomo/constant"
)

func TestTransportSetupCategoriesAreTypedAndRedacted(t *testing.T) {
	for _, tc := range []struct{ err error; want setupReason }{
		{errPathChanged, setupHandoff},
		{errReopenTransport, setupReopenFailed},
		{context.Canceled, setupCancelled},
		{context.DeadlineExceeded, setupTimeout},
		{&tls.CertificateVerificationError{Err: errors.New("fixture.secret")}, setupCertificate},
		{&net.DNSError{Err: "fixture.secret", Name: "fixture.invalid"}, setupDNS},
		{fmt.Errorf("fixture.secret: %w", syscall.ECONNRESET), setupReset},
		{syscall.ECONNREFUSED, setupRefused},
		{syscall.EHOSTUNREACH, setupUnreachable},
		{io.ErrClosedPipe, setupClosed},
		{io.ErrUnexpectedEOF, setupEOF},
		{errors.New("fixture.secret: connection reset by peer"), setupUnknown},
		{errors.New("fixture.secret: authentication failed"), setupUnknown},
	} {
		if got := classifySetupFailure(tc.err); got != tc.want {
			t.Fatalf("unexpected fixed error category %d instead of %d", got, tc.want)
		}
	}
}

func TestTransportCountersBoundedAggregateConcurrentFailures(t *testing.T) {
	var d transportDiagnostics
	var wg sync.WaitGroup
	for i := 0; i < 32; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			d.record(C.AnyTLS, setupTCP, fmt.Errorf("fixture.secret: %w", syscall.ECONNRESET), time.Second)
			d.record(C.AnyTLS, setupTCP, nil, time.Second)
		}()
	}
	wg.Wait()
	d.record(C.Hysteria2, setupUDP, context.DeadlineExceeded, 20*time.Second)
	d.record(C.Vless, setupTCP, errors.New("fixture.secret"), 10*time.Hour)
	d.record(C.WireGuard, setupUDP, errors.New("fixture.secret"), time.Second)
	d.buckets[0][setupTCP][setupReset].count.Store(1000000)
	lines := d.snapshot()
	if len(lines) != 3 {
		t.Fatal("unexpected diagnostic dimensions")
	}
	got := strings.Join(lines, "\n")
	for _, want := range []string{
		"protocol=anytls phase=tcp_setup result=reset count=999999 elapsed_ms=1000",
		"protocol=hy2 phase=udp_setup result=timeout count=1 elapsed_ms=20000",
		"protocol=vless phase=tcp_setup result=unknown count=1 elapsed_ms=999999",
	} {
		if !strings.Contains(got, want) { t.Fatalf("missing aggregate %s", want) }
	}
	if strings.Contains(got, "fixture.secret") {
		t.Fatal("error text exposed")
	}
}

func TestClearMobileTransportDiagnosticsIsAtomicGenerationSwap(t *testing.T) {
	previous := setupFailures.Load()
	defer setupFailures.Store(previous)
	ClearMobileTransportDiagnostics()
	old := setupFailures.Load()
	old.record(C.AnyTLS, setupTCP, syscall.ECONNRESET, time.Second)
	if len(SnapshotMobileTransportDiagnostics()) != 1 {
		t.Fatal("missing failure")
	}
	ClearMobileTransportDiagnostics()
	// Model a concurrent record that loaded the old pointer before clear.
	old.record(C.AnyTLS, setupTCP, syscall.ECONNRESET, time.Second)
	if len(SnapshotMobileTransportDiagnostics()) != 0 {
		t.Fatal("retired diagnostic generation repopulated cleared records")
	}
	setupFailures.Load().record(C.Vless, setupUDP, context.DeadlineExceeded, time.Second)
	if rows := SnapshotMobileTransportDiagnostics(); len(rows) != 1 || !strings.Contains(rows[0], "protocol=vless") {
		t.Fatal("new failures not retained after clear")
	}
}
