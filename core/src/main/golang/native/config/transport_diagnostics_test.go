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

	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/component/dialer"
	"github.com/metacubex/mihomo/component/resolver"
	tlsClient "github.com/metacubex/mihomo/component/tls"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/quic-go"
	coreTLS "github.com/metacubex/tls"
	coreUTLS "github.com/metacubex/utls"
)

func TestTransportSetupCategoriesAreTypedAndRedacted(t *testing.T) {
	for _, tc := range []struct{ err error; want setupReason }{
		{errPathChanged, setupHandoff},
		{errReopenTransport, setupReopenFailed},
		{context.Canceled, setupCancelled},
		{context.DeadlineExceeded, setupTimeout},
		{syscall.ETIMEDOUT, setupTimeout},
		{resolver.ErrIPNotFound, setupDNS},
		{dialer.ErrorNoIpAddress, setupDNS},
		{&quic.TransportError{ErrorCode: 0x128}, setupTLSAlert},
		{&quic.TransportError{ErrorCode: 0x1}, setupUnknown},
		{errors.New("fixture.secret: TLS alert 40"), setupUnknown},
		{fmt.Errorf("fixture.secret: %w", tlsClient.ErrRealityAuthentication), setupRealityAuth},
		{errors.New("REALITY authentication failed"), setupUnknown},
		{&tls.CertificateVerificationError{Err: errors.New("fixture.secret")}, setupCertificate},
		{&coreTLS.CertificateVerificationError{Err: errors.New("fixture.secret")}, setupCertificate},
		{&coreUTLS.CertificateVerificationError{Err: errors.New("fixture.secret")}, setupCertificate},
		{coreTLS.AlertError(40), setupTLSAlert},
		{fmt.Errorf("fixture.secret: %w", coreUTLS.AlertError(40)), setupTLSAlert},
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
			t.Fatalf("unexpected fixed error category for %T: %d instead of %d", tc.err, got, tc.want)
		}
	}
}

func TestTransportCountersBoundedAggregateConcurrentOutcomes(t *testing.T) {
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
	if len(lines) != 4 {
		t.Fatal("unexpected diagnostic dimensions")
	}
	got := strings.Join(lines, "\n")
	for _, want := range []string{
		"protocol=anytls phase=tcp_setup result=reset count=999999 elapsed_ms=1000",
		"protocol=anytls phase=tcp_setup result=ok count=32 elapsed_ms=1000",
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
	if len(setupFailures.Load().snapshot()) != 1 {
		t.Fatal("missing failure")
	}
	ClearMobileTransportDiagnostics()
	// Model a concurrent record that loaded the old pointer before clear.
	old.record(C.AnyTLS, setupTCP, syscall.ECONNRESET, time.Second)
	if len(setupFailures.Load().snapshot()) != 0 {
		t.Fatal("retired diagnostic generation repopulated cleared records")
	}
	setupFailures.Load().record(C.Vless, setupUDP, context.DeadlineExceeded, time.Second)
	if rows := setupFailures.Load().snapshot(); len(rows) != 1 || !strings.Contains(rows[0], "protocol=vless") {
		t.Fatal("new failures not retained after clear")
	}
}

// Coverage is an instantaneous count of the static wrappers, never a total
// number of nodes. Clear removes counters but not the installed profile.
func TestTransportCoverageGaugeIncludingDefaultAndClear(t *testing.T) {
	previous := installedTransports.Load()
	previousDiagnostics := setupFailures.Load()
	defer installedTransports.Store(previous)
	defer setupFailures.Store(previousDiagnostics)
	clients := mobileTransports{
		&mobileTransport{diagnosticKind: C.Vless},
		&mobileTransport{diagnosticKind: C.Vless},
		&mobileTransport{diagnosticKind: C.Hysteria2, skipVerify: true},
	}
	installedTransports.Store(&mobileProfile{clients: clients})
	ClearMobileTransportDiagnostics()
	assertCoverage := func(vless, hy2 string) {
		t.Helper()
		rows := SnapshotMobileTransportDiagnostics()
		got := strings.Join(rows, "\n")
		if len(rows) != 5 {
			t.Fatal("coverage must include wrappers and certificate settings")
		}
		for _, want := range []string{
			"protocol=anytls phase=coverage result=wrapped_static count=0 elapsed_ms=0",
			"protocol=hy2 phase=coverage result=skip_verify count="+hy2+" elapsed_ms=0",
			"protocol=hy2 phase=coverage result=wrapped_static count=" + hy2 + " elapsed_ms=0",
			"protocol=vless phase=coverage result=wrapped_static count=" + vless + " elapsed_ms=0",
		} {
			if !strings.Contains(got, want) {
				t.Fatalf("missing coverage gauge %s", want)
			}
		}
	}
	assertCoverage("2", "1")
	setupFailures.Load().record(C.Vless, setupTCP, nil, time.Second)
	ClearMobileTransportDiagnostics()
	assertCoverage("2", "1")
	installedTransports.Store(nil)
	assertCoverage("0", "0")
}

func TestTransportDiagnosticOutcomesAndInflightClear(t *testing.T) {
	previous := setupFailures.Load()
	defer setupFailures.Store(previous)
	ClearMobileTransportDiagnostics()

	started := make(chan struct{})
	release := make(chan struct{})
	var once sync.Once
	unblock := func() { once.Do(func() { close(release) }) }
	defer unblock()
	f := &fixtureTransport{onDial: func(ctx context.Context) {
		close(started)
		select {
		case <-release:
		case <-ctx.Done():
		}
	}}
	p := &mobileTransport{ProxyAdapter: f, current: &pathClient{adapter: f}, diagnosticKind: C.Vless}
	defer p.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	done := make(chan error, 1)
	go func() {
		_, err := p.DialContext(ctx, &C.Metadata{})
		done <- err
	}()
	select {
	case <-started:
	case <-ctx.Done():
		t.Fatal("fixture dial did not start")
	}
	ClearMobileTransportDiagnostics()
	unblock()
	select {
	case err := <-done:
		if err != nil {
			t.Fatal("clear changed in-flight connection outcome")
		}
	case <-ctx.Done():
		t.Fatal("fixture dial did not finish")
	}
	if rows := setupFailures.Load().snapshot(); len(rows) != 0 {
		t.Fatal("pre-clear dial repopulated the new generation")
	}
	f.onDial = nil

	if _, err := p.DialContext(ctx, &C.Metadata{}); err != nil {
		t.Fatal("successful adapter setup failed")
	}
	if _, err := p.ListenPacketContext(ctx, &C.Metadata{}); err != nil {
		t.Fatal("successful packet setup failed")
	}
	// No valid connection from a defective adapter is not diagnostic success.
	if c, err := dialOnPath(p, ctx, &C.Metadata{}, setupTCP,
		func(outbound.ProxyAdapter, context.Context, *C.Metadata) (C.Conn, error) { return nil, nil }); c != nil || err != nil {
		t.Fatal("diagnostics changed the adapter's return values")
	}
	badCtx, stop := context.WithCancel(ctx)
	stop()
	if _, err := p.DialContext(badCtx, &C.Metadata{}); err != context.Canceled {
		t.Fatal("caller cancellation not preserved")
	}

	got := strings.Join(setupFailures.Load().snapshot(), "\n")
	for _, want := range []string{
		"protocol=vless phase=tcp_setup result=ok count=1 ",
		"protocol=vless phase=udp_setup result=ok count=1 ",
		"protocol=vless phase=tcp_setup result=unknown count=1 ",
		"protocol=vless phase=tcp_setup result=cancelled count=1 ",
	} {
		if !strings.Contains(got, want) {
			t.Fatalf("unexpected transport result, missing %s", want)
		}
	}
}
