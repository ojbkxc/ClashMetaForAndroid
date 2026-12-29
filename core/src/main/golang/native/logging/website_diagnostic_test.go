package logging

import (
	"bufio"
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"strings"
	"syscall"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/common/utils"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/component/dialer"
	"github.com/metacubex/mihomo/component/resolver"
	tlsClient "github.com/metacubex/mihomo/component/tls"
	"github.com/metacubex/quic-go"
	coreTLS "github.com/metacubex/tls"
	coreUTLS "github.com/metacubex/utls"
)

// Real adapter.URLTest with an injected dial and in-memory HTTP stream.
// It never opens a socket or uses a real subscription or endpoint.
type websiteDiagnosticProxy struct {
	C.ProxyAdapter
	name string
	kind C.AdapterType
	dial func(context.Context) (C.Conn, error)
}

func (p *websiteDiagnosticProxy) Name() string           { return p.name }
func (p *websiteDiagnosticProxy) Type() C.AdapterType    { return p.kind }
func (p *websiteDiagnosticProxy) Addr() string            { return "fixture.invalid:443" }
func (p *websiteDiagnosticProxy) ProxyInfo() C.ProxyInfo  { return C.ProxyInfo{} }
func (p *websiteDiagnosticProxy) DialContext(ctx context.Context, _ *C.Metadata) (C.Conn, error) {
	return p.dial(ctx)
}

func fakeWebsiteResponse(ctx context.Context, p *websiteDiagnosticProxy, status int) (C.Conn, error) {
	client, server := net.Pipe()
	deadline, _ := ctx.Deadline()
	_ = server.SetDeadline(deadline)
	go func() {
		defer server.Close()
		req, err := http.ReadRequest(bufio.NewReader(server))
		if err != nil {
			return
		}
		_ = req.Body.Close()
		if status == 0 {
			// Malformed response bytes, not an idle-connection EOF.
			// A fresh HTTP transport cannot validly interpret this status
			// line or retry it as an unused keep-alive connection.
			_, _ = io.WriteString(server, "HTTP/1.1 BAD Fixture\r\n\r\n")
			return
		}
		_, _ = io.WriteString(server, fmt.Sprintf("HTTP/1.1 %d Fixture\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", status))
	}()
	return outbound.NewConn(client, p), nil
}

func TestExistingURLTestEmitsOneTerminalDiagnostic(t *testing.T) {
	oldUnified := adapter.UnifiedDelay.Load()
	adapter.UnifiedDelay.Store(false)
	defer adapter.UnifiedDelay.Store(oldUnified)
	expected, err := utils.NewUnsignedRanges[uint16]("204")
	if err != nil { t.Fatal(err) }

	for _, tc := range []struct {
		name, phase, result string
		status int
		dialErr error
		invalidURL bool
		wantAlive bool
	}{
		{name: "success", phase: "website_response", result: "ok", status: 204, wantAlive: true},
		{name: "status mismatch", phase: "website_response", result: "status_mismatch", status: 200},
		{name: "dial refusal", phase: "website_dial", result: "refused", dialErr: fmt.Errorf("fixture-secret %w", syscall.ECONNREFUSED)},
		{name: "dial certificate", phase: "website_dial", result: "certificate", dialErr: x509.UnknownAuthorityError{}},
		{name: "stdlib TLS certificate", phase: "website_dial", result: "certificate", dialErr: &tls.CertificateVerificationError{Err: errors.New("fixture-secret")}},
		{name: "core TLS certificate", phase: "website_dial", result: "certificate", dialErr: &coreTLS.CertificateVerificationError{Err: errors.New("fixture-secret")}},
		{name: "core uTLS certificate", phase: "website_dial", result: "certificate", dialErr: &coreUTLS.CertificateVerificationError{Err: errors.New("fixture-secret")}},
		{name: "generic TLS alert", phase: "website_dial", result: "tls_alert", dialErr: coreTLS.AlertError(40)},
		{name: "REALITY verifier", phase: "website_dial", result: "reality_auth", dialErr: fmt.Errorf("fixture-secret: %w", tlsClient.ErrRealityAuthentication)},
		{name: "untyped REALITY text", phase: "website_dial", result: "error", dialErr: errors.New("REALITY authentication failed")},
		{name: "empty lookup", phase: "website_dial", result: "dns_no_address", dialErr: fmt.Errorf("fixture-secret: %w", resolver.ErrIPNotFound)},
		{name: "empty addresses", phase: "website_dial", result: "dns_no_address", dialErr: dialer.ErrorNoIpAddress},
		{name: "resolver error", phase: "website_dial", result: "dns", dialErr: &net.DNSError{Name: "fixture-secret.invalid"}},
		{name: "resolver timeout", phase: "website_dial", result: "dns_timeout", dialErr: &net.DNSError{IsTimeout:true}},
		{name: "disabled family", phase: "website_dial", result: "ip_policy", dialErr: resolver.ErrIPv6Disabled},
		{name: "QUIC reset", phase: "website_dial", result: "quic_reset", dialErr: &quic.StatelessResetError{}},
		{name: "QUIC error", phase: "website_dial", result: "quic_transport", dialErr: &quic.TransportError{ErrorCode:1}},
		{name: "QUIC crypto alert", phase: "website_dial", result: "tls_alert", dialErr: &quic.TransportError{ErrorCode:0x128}},
		{name: "wrapped typed DNS", phase: "website_dial", result: "dns", dialErr: fmt.Errorf("fixture-secret %w", &net.DNSError{Name: "fixture-secret"})},
		{name: "dial EOF", phase: "website_dial", result: "eof", dialErr: fmt.Errorf("fixture-secret %w", io.EOF)},
		{name: "opaque dial error", phase: "website_dial", result: "error", dialErr: fmt.Errorf("fixture-secret connection reset by peer")},
		{name: "dial canceled", phase: "website_dial", result: "canceled", dialErr: context.Canceled},
		{name: "dial timeout", phase: "website_dial", result: "timeout", dialErr: context.DeadlineExceeded},
		{name: "malformed HTTP response", phase: "website_request", result: "error"},
		{name: "invalid test URL", phase: "website_prepare", result: "error", invalidURL: true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			ClearNetworkDiagnostics()
			defer ClearNetworkDiagnostics()
			const url = "http://fixture.invalid/fixture-secret?token=fixture-secret"
			target := url
			if tc.invalidURL { target = "://invalid-fixture-secret" }
			p := &websiteDiagnosticProxy{kind: C.Vless, name: "fixture-secret"}
			dials := 0
			p.dial = func(ctx context.Context) (C.Conn, error) {
				dials++
				if tc.dialErr != nil { return nil, tc.dialErr }
				return fakeWebsiteResponse(ctx, p, tc.status)
			}
			proxy := adapter.NewProxy(p)
			ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
			defer cancel()
			ctx = adapter.WithDiagnosticBatch(ctx)
			_, _ = proxy.URLTest(ctx, target, expected)
			rows, dropped := DrainNetworkDiagnostics(128)
			if len(rows) != 1 || dropped != 0 {
				t.Fatalf("wanted one terminal diagnostic, got %d (dropped %d)", len(rows), dropped)
			}
			prefix := fmt.Sprintf("[APP] NETDIAG v2 kind=health protocol=vless phase=%s result=%s count=1 elapsed_ms=", tc.phase, tc.result)
			suffix := fmt.Sprintf(" node=%016x batch=%016x", proxy.DiagnosticNodeID(), adapter.DiagnosticBatchID(ctx))
			if !strings.HasPrefix(rows[0].Message, prefix) || !strings.HasSuffix(rows[0].Message, suffix) || strings.Contains(rows[0].Message, "fixture-secret") || strings.Contains(rows[0].Message, ".invalid") {
				t.Fatalf("unexpected diagnostic or private field: %s", rows[0].Message)
			}
			if got := proxy.AliveForTestUrl(target); got != tc.wantAlive {
				t.Fatalf("observer changed original AliveForTestUrl: got %t, want %t", got, tc.wantAlive)
			}
			wantDials := 1
			if tc.invalidURL { wantDials = 0 }
			if dials != wantDials { t.Fatal("observer added a connection attempt") }
		})
	}
}

func TestWebsiteObserverFiltersNonNodeAndNonCanonicalRows(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	sample := adapter.URLTestObservation{Phase: "website_response", Result: "ok", Elapsed: time.Second}
	for _, p := range []*websiteDiagnosticProxy{
		{kind: C.Vless, name: "剩余流量：12 GB"},
		{kind: C.URLTest, name: "fixture-group"},
		{kind: C.Direct, name: "fixture-direct"},
	} {
		recordWebsiteDiagnostic(adapter.NewProxy(p), sample)
	}
	p := adapter.NewProxy(&websiteDiagnosticProxy{kind: C.Vless, name: "fixture-secret"})
	recordWebsiteDiagnostic(p, adapter.URLTestObservation{Phase: "website_response", Result: "fixture-secret"})
	if rows, dropped := DrainNetworkDiagnostics(128); len(rows) != 0 || dropped != 0 {
		t.Fatal("observer retained non-node or untrusted labels")
	}
}


func TestURLTestReceiptSameInstanceAndRetiredScope(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	p := &websiteDiagnosticProxy{kind: C.Vless, name: "fixture-secret"}
	p.dial = func(context.Context) (C.Conn, error) { return nil, io.EOF }
	first, second := adapter.NewProxy(p), adapter.NewProxy(p)
	firstID, secondID := first.DiagnosticNodeID(), second.DiagnosticNodeID()
	if firstID == 0 || secondID == 0 || firstID == secondID || firstID != first.DiagnosticNodeID() {
		t.Fatal("identifiers do not belong to exact adapter instances")
	}
	_, _ = first.URLTest(context.Background(), "http://fixture.invalid/", nil)
	_, _ = first.URLTest(context.Background(), "http://fixture.invalid/", nil)
	scope := &adapter.URLTestScope{}
	ctx := scope.Bind(adapter.WithDiagnosticBatch(context.Background()))
	scope.Expire()
	_, _ = second.URLTest(ctx, "http://fixture.invalid/", nil)
	rows, lost := DrainNetworkDiagnostics(128)
	if lost != 0 || len(rows) != 2 {
		t.Fatal("retired scope emitted a receipt or existing test was duplicated")
	}
	suffix := fmt.Sprintf(" node=%016x batch=0000000000000000", firstID)
	for _, r := range rows {
		if !strings.HasSuffix(r.Message, suffix) {
			t.Fatal("unscoped attempts do not preserve the exact node ID", r.Message)
		}
	}
}
