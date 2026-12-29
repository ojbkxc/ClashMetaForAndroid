package config

import (
	"context"
	"encoding/base64"
	"errors"
	"io"
	"net"
	"net/netip"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	C "github.com/metacubex/mihomo/constant"
)

func TestHy2ColdQueueHonorsIndividualDeadlines(t *testing.T) {
	for _, independent := range []bool{false, true} {
		row := map[string]any{"name": "fixture", "type": "hysteria2", "server": "fixture.invalid", "port": 443, "password": "fixture"}
		if independent {
			row["handshake-timeout"] = 8
		}
		p, err := adapter.ParseProxy(row)
		if err != nil {
			t.Fatal(err)
		}
		defer p.Close()
		clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"fixture": p})
		if len(clients) != 1 || clients[0].guardQUICOpen == independent {
			t.Fatal("unexpected handling of independent handshake")
		}
		if independent {
			continue
		}
		transport := clients[0]
		var calls atomic.Int32
		started, release := make(chan struct{}), make(chan struct{})
		open := func(outbound.ProxyAdapter, context.Context, *C.Metadata) (C.Conn, error) {
			if calls.Add(1) == 1 {
				close(started)
				<-release
				return nil, io.EOF
			}
			return &fixtureStream{}, nil
		}
		done := make(chan error, 1)
		go func() {
			_, err := dialOnPath(transport, context.Background(), &C.Metadata{}, setupTCP, open)
			done <- err
		}()
		select {
		case <-started:
		case <-time.After(2 * time.Second):
			close(release)
			t.Fatal("cold dial never started")
		}
		ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
		defer cancel()
		waiter := make(chan error, 1)
		go func() {
			_, err := dialOnPath(transport, ctx, &C.Metadata{}, setupTCP, open)
			waiter <- err
		}()
		select {
		case err := <-waiter:
			if !errors.Is(err, context.DeadlineExceeded) || calls.Load() != 1 {
				t.Error("queued dial entered the adapter or ignored timeout")
			}
		case <-time.After(time.Second):
			t.Error("queued dial blocked behind QUIC handshake")
		}
		close(release)
		if err := <-done; !errors.Is(err, io.EOF) {
			t.Fatal("lost original failure")
		}
		c, err := dialOnPath(transport, context.Background(), &C.Metadata{}, setupTCP, open)
		if err != nil || c == nil || calls.Load() != 2 || len(transport.current.opening) != 1 {
			t.Fatal("first success did not return the QUIC token")
		}
		_ = c.Close()
		// A session can expire long after the first successful stream.
		// Hold the next offer, then cancel a second waiter on that same path.
		<-transport.current.opening
		retryCtx, retryCancel := context.WithTimeout(context.Background(), 25*time.Millisecond)
		_, retryErr := dialOnPath(transport, retryCtx, &C.Metadata{}, setupTCP, open)
		retryCancel()
		transport.current.opening <- struct{}{}
		if !errors.Is(retryErr, context.DeadlineExceeded) || calls.Load() != 2 {
			t.Fatal("reconnect waiter entered the adapter")
		}
	}
}

type stalledTLSDialer struct {
	C.Dialer
	conn net.Conn
}

func (d *stalledTLSDialer) DialContext(context.Context, string, string) (net.Conn, error) {
	return d.conn, nil
}

// The local peer reads the ClientHello, but never responds. Exercise the
// actual subscription-style TLS clients without sending data off the host.
func TestHandoffCancelsStalledMobileTLS(t *testing.T) {
	previous := setupFailures.Load()
	defer setupFailures.Store(previous)
	ClearMobileTransportDiagnostics()
	for _, kind := range []string{"anytls", "vless"} {
		t.Run(kind, func(t *testing.T) {
			row := map[string]any{"name": "fixture", "type": kind, "server": "fixture.invalid", "port": 443, "client-fingerprint": "chrome", "udp": true}
			if kind == "vless" {
				row["uuid"] = "11111111-1111-4111-8111-111111111111"
				row["flow"], row["tls"], row["servername"] = "xtls-rprx-vision", true, "fixture.invalid"
				key := base64.RawURLEncoding.EncodeToString(append([]byte{9}, make([]byte, 31)...))
				row["reality-opts"] = map[string]any{"public-key": key, "short-id": "01ab"}
			} else {
				row["sni"], row["password"], row["skip-cert-verify"] = "fixture.invalid", "fixture", true
				row["alpn"] = []string{"h2", "http/1.1"}
			}
			client, server := net.Pipe()
			defer client.Close()
			defer server.Close()
			p, err := adapter.ParseProxy(row, adapter.WithDialerForAPI(&stalledTLSDialer{conn: client}))
			if err != nil {
				t.Fatal(err)
			}
			defer p.Close()
			clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"fixture": p})
			if len(clients) != 1 {
				t.Fatal("missing mobile guard")
			}
			ctx, cancel := context.WithTimeout(context.Background(), 6*time.Second)
			defer cancel()
			done := make(chan error, 1)
			go func() {
				c, err := p.DialContext(ctx, &C.Metadata{Host: "destination.invalid", DstPort: 443})
				if c != nil {
					c.Close()
					t.Error("stale TLS connection accepted")
				}
				done <- err
			}()
			_ = server.SetDeadline(time.Now().Add(3 * time.Second))
			var first [1]byte
			if _, err := io.ReadFull(server, first[:]); err != nil || first[0] != 22 {
				t.Fatal("no TLS handshake started", err)
			}
			go io.Copy(io.Discard, server)
			clients.reset()
			select {
			case err := <-done:
				if !errors.Is(err, errPathChanged) || ctx.Err() != nil {
					t.Fatal("handoff did not cancel the old TLS setup", err)
				}
				phase := "tls"
				if kind == "vless" {
					phase = "reality"
				}
				report := strings.Join(setupFailures.Load().snapshot(), " ")
				if !strings.Contains(report, "protocol="+kind+" phase="+phase+" result=") || strings.Contains(report, "fixture.invalid") {
					t.Fatal("stage missing or identifier logged")
				}
			case <-time.After(2 * time.Second):
				t.Fatal("stale setup waited for original deadline")
			}
		})
	}
}

func TestFailedMobileUDPDoesNotPolluteNextRoute(t *testing.T) {
	for _, kind := range []C.AdapterType{C.Hysteria2, C.Vless, C.AnyTLS} {
		base := &fixtureTransport{Base: outbound.NewBase(outbound.BaseOption{Type: kind})}
		p := &mobileTransport{ProxyAdapter: base, current: &pathClient{adapter: base}, diagnosticKind: kind}
		for _, before := range []netip.Addr{{}, netip.MustParseAddr("192.0.2.9")} {
			m := &C.Metadata{Host: "fixture.invalid", DstIP: before, NetWork: C.UDP}
			_, err := dialOnPath(p, context.Background(), m, setupUDP, func(_ outbound.ProxyAdapter, _ context.Context, dst *C.Metadata) (C.PacketConn, error) {
				dst.DstIP = netip.MustParseAddr("192.0.2.1")
				return nil, io.EOF
			})
			if !errors.Is(err, io.EOF) || m.DstIP != before {
				t.Fatal("failed UDP dial contaminated retry", kind)
			}
		}
		p.Close()
	}
}

type slowRetired struct {
	outbound.ProxyAdapter
	close func()
}

func (s *slowRetired) Close() error { s.close(); return nil }

func TestMobileClosesBoundedAndJoined(t *testing.T) {
	var previous []outbound.ProxyAdapter
	started, release, done := make(chan struct{}, 15), make(chan struct{}), make(chan struct{})
	var closed, active, peak atomic.Int32
	for i := 0; i < 15; i++ {
		previous = append(previous, &slowRetired{close: func() {
			n := active.Add(1)
			for old := peak.Load(); n > old; old = peak.Load() {
				if peak.CompareAndSwap(old, n) {
					break
				}
			}
			started <- struct{}{}
			<-release
			active.Add(-1)
			closed.Add(1)
		}})
	}
	go func() { closeRetiredClients(previous); close(done) }()
	for i := 0; i < 4; i++ {
		select {
		case <-started:
		case <-time.After(2 * time.Second):
			close(release)
			t.Fatal("one stalled client blocked unrelated cleanup")
		}
	}
	select {
	case <-done:
		t.Fatal("returned before closes")
	default:
	}
	close(release)
	<-done
	if peak.Load() != 4 || closed.Load() != 15 {
		t.Fatal("close count or concurrency", peak.Load(), closed.Load())
	}
}
