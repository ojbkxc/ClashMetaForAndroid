package tunnel

import (
	"context"
	"crypto/x509"
	"errors"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"syscall"
	"testing"
	"time"

	"github.com/metacubex/mihomo/component/dialer"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/quic-go"
	"github.com/metacubex/tls"
)

func TestQUICProfileSafety(t *testing.T) {
	p := sampleProxy("127.0.0.1:443", C.Hysteria2)
	for _, raw := range []map[string]any{
		{"type": "hysteria2", "skip-cert-verify": true},
		{"type": "hysteria2", "fingerprint": "pinned"},
		{"type": "hysteria2", "obfs": "salamander"},
		{"type": "hysteria2", "Obfs": "gecko"},
		{"type": "hysteria2", "ports": "443-448"},
		{"type": "hysteria2", "realm-opts": map[string]any{"enable": true}},
		{"type": "hysteria2", "ech_opts": map[string]any{}},
		{"type": "hysteria2", "alpn": []any{"private-alpn"}},
		{"type": "hysteria2", "dialer-proxy": "group"},
		{"type": "hysteria2", "private-key": "do-not-use"},
		{"type": "hysteria2", "unknown-future-transport": true},
		{"type": "hysteria2", "server-name": "not-canonicalized"},
	} {
		if _, ok := directNodeTarget(raw, p); ok {
			t.Fatal("accepted nonstandard Hysteria2 profile")
		}
	}
	raw := map[string]any{"type": "hysteria2", "sni": "node.example", "alpn": []any{"h3"}, "password": "unused", "skip-cert-verify": false}
	a, ok := directNodeTarget(raw, p)
	if !ok || a.kind != "quic" || a.serverName != "node.example" {
		t.Fatal("lost verified transport")
	}
	for _, s := range []quic.ConnectionStats{
		{}, {PacketsReceived: 4, LatestRTT: 100 * time.Millisecond},
		{PacketsReceived: 2, LatestRTT: 0, MeanDeviation: time.Millisecond},
		{PacketsReceived: 3, LatestRTT: 65535 * time.Millisecond, MeanDeviation: time.Millisecond},
	} {
		if measuredQUICRTT(s) != unknownDisplayDelay {
			t.Fatal("accepted synthetic / invalid RTT")
		}
	}
}

func TestVerifiedQUICHandshakeLoopback(t *testing.T) {
	// Use the Go test server's local fixture certificate and trust it only in
	// this test. No external endpoint and no mutation of the app CA store.
	tlsFixture := httptest.NewTLSServer(http.NotFoundHandler())
	defer tlsFixture.Close()
	cert := tlsFixture.TLS.Certificates[0]
	serverTLS := &tls.Config{Certificates: []tls.Certificate{{Certificate: cert.Certificate, PrivateKey: cert.PrivateKey}}, NextProtos: []string{"h3"}, MinVersion: tls.VersionTLS13}
	// Observe the client before handshake completion. A normal listener may
	// never deliver a connection that closes as soon as its RTT is available.
	server, err := quic.ListenAddrEarly("127.0.0.1:0", serverTLS, &quic.Config{EnableDatagrams: true})
	if err != nil {
		t.Fatal(err)
	}
	defer server.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	streams := make(chan error, 1)
	go func() {
		c, err := server.Accept(ctx)
		if err != nil {
			streams <- err
			return
		}
		if _, err := c.AcceptStream(ctx); err == nil {
			streams <- errors.New("probe opened application stream")
		} else if ctx.Err() != nil {
			streams <- ctx.Err()
		} else {
			streams <- nil
		}
	}()
	roots := x509.NewCertPool()
	roots.AddCert(tlsFixture.Certificate())
	client := &tls.Config{RootCAs: roots, ServerName: "127.0.0.1", NextProtos: []string{"h3"}, MinVersion: tls.VersionTLS13}
	old := dialer.DefaultSocketHook
	defer func() { dialer.DefaultSocketHook = old }()
	var hooks atomic.Int32
	dialer.DefaultSocketHook = func(_ string, _ string, _ syscall.RawConn) error { hooks.Add(1); return nil }
	got := handshakeRTT(ctx, server.Addr().String(), nil, client)
	if got < 1 || got >= unknownDisplayDelay || hooks.Load() == 0 {
		t.Fatalf("real QUIC RTT %d, protected socket hooks %d", got, hooks.Load())
	}
	select {
	case err := <-streams:
		if err != nil {
			t.Fatal(err)
		}
	case <-ctx.Done():
		t.Fatal("loopback stream check timed out")
	}
	invalid := client.Clone()
	invalid.ServerName = "wrong-name.example"
	if got := handshakeRTT(ctx, server.Addr().String(), nil, invalid); got != unknownDisplayDelay {
		t.Fatal("unverified TLS produced RTT")
	}
	invalid = client.Clone()
	invalid.RootCAs = x509.NewCertPool()
	if got := handshakeRTT(ctx, server.Addr().String(), nil, invalid); got != unknownDisplayDelay {
		t.Fatal("untrusted TLS produced RTT")
	}
}
