package config

import (
	"context"
	"crypto/tls"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	C "github.com/metacubex/mihomo/constant"
)

type fixtureStream struct {
	C.Conn
	closes atomic.Int32
}

func (s *fixtureStream) Close() error { s.closes.Add(1); return nil }

type fixtureDatagrams struct {
	C.PacketConn
	closes atomic.Int32
}

func (s *fixtureDatagrams) Close() error { s.closes.Add(1); return nil }

type fixtureTransport struct {
	*outbound.Base
	onDial  func(context.Context)
	closes  atomic.Int32
	stream  fixtureStream
	packets fixtureDatagrams
}

func (f *fixtureTransport) DialContext(ctx context.Context, _ *C.Metadata) (C.Conn, error) {
	if f.onDial != nil {
		f.onDial(ctx)
	}
	return &f.stream, nil
}

func (f *fixtureTransport) ListenPacketContext(ctx context.Context, target *C.Metadata) (C.PacketConn, error) {
	target.DstIP = netip.MustParseAddr("192.0.2.11")
	if f.onDial != nil {
		f.onDial(ctx)
	}
	return &f.packets, nil
}

func (f *fixtureTransport) Close() error { f.closes.Add(1); return nil }

func TestTransportHandoffRejectsLateDialsAndSharesFreshClient(t *testing.T) {
	started := make(chan context.Context, 2)
	release := make(chan struct{})
	base := outbound.NewBase(outbound.BaseOption{Name: "fixture", Type: C.AnyTLS})
	stale := &fixtureTransport{Base: base, onDial: func(ctx context.Context) {
		started <- ctx
		<-release // a late success despite cancellation
	}}
	fresh := &fixtureTransport{Base: base}
	var builds atomic.Int32
	p := &mobileTransport{ProxyAdapter: stale, current: &pathClient{adapter: stale},
		reopen: func() (outbound.ProxyAdapter, error) {
			builds.Add(1)
			return fresh, nil
		}}
	defer p.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	done := make(chan error, 2)
	packetTarget := &C.Metadata{Host: "fixture.invalid"}
	go func() {
		c, err := p.DialContext(ctx, &C.Metadata{})
		if c != nil {
			t.Error("returned stale stream")
		}
		done <- err
	}()
	go func() {
		c, err := p.ListenPacketContext(ctx, packetTarget)
		if c != nil {
			t.Error("returned stale datagram path")
		}
		done <- err
	}()
	wait := func() context.Context {
		select {
		case dial := <-started:
			return dial
		case <-ctx.Done():
			t.Fatal("old dials never started")
			return nil
		}
	}
	first, second := wait(), wait()
	group := mobileTransports{p}
	group.reset()
	group.reset()
	if first.Err() == nil || second.Err() == nil || ctx.Err() != nil || stale.closes.Load() != 0 || builds.Load() != 0 {
		t.Error("handoff must cancel pending setup, leave the parent alive and avoid eager reconnects")
	}
	var wg sync.WaitGroup
	for i := 0; i < 32; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			conn, err := p.DialContext(ctx, &C.Metadata{})
			if err != nil || conn != &fresh.stream {
				t.Error("new dial used stale client")
			}
		}()
	}
	wg.Wait()
	close(release)
	for i := 0; i < 2; i++ {
		select {
		case err := <-done:
			if !errors.Is(err, errPathChanged) {
				t.Fatalf("missing handoff error: %v", err)
			}
		case <-ctx.Done():
			t.Fatal("old dial stuck")
		}
	}
	if packetTarget.DstIP.IsValid() || stale.closes.Load() != 1 || stale.stream.closes.Load() != 1 || stale.packets.closes.Load() != 1 {
		t.Fatal("late result leaked, reused DNS or closed twice")
	}
	if builds.Load() != 1 || fresh.closes.Load() != 0 {
		t.Fatal("concurrent dials rebuilt more than once or old cleanup closed fresh client")
	}
	_ = p.Close()
	_ = p.Close()
	if _, err := p.DialContext(ctx, &C.Metadata{}); err != io.ErrClosedPipe || fresh.closes.Load() != 1 || builds.Load() != 1 {
		t.Fatal("closed adapter was resurrected or closed twice")
	}
}

func TestTransportResetIsScopedToProfileAndPreservesVless(t *testing.T) {
	older := &fixtureTransport{}
	newer := &fixtureTransport{}
	vless := &mobileTransport{ProxyAdapter: older, current: &pathClient{adapter: older}}
	replacement := &mobileTransport{ProxyAdapter: newer, current: &pathClient{adapter: newer}}
	defer vless.Close()
	defer replacement.Close()
	previous := installedTransports.Load()
	defer installedTransports.Store(previous)
	installedTransports.Store(&mobileProfile{clients: mobileTransports{vless}})
	old, _ := vless.DialContext(context.Background(), &C.Metadata{})
	before := vless.current
	reset := PrepareTransportReset()
	installedTransports.Store(&mobileProfile{clients: mobileTransports{replacement}})
	_, _ = replacement.DialContext(context.Background(), &C.Metadata{})
	other := replacement.current
	reset()
	again, err := vless.DialContext(context.Background(), &C.Metadata{})
	if err != nil || again != old || vless.current == before || older.closes.Load() != 0 || replacement.current != other {
		t.Fatal("retired replacement profile or rebuilt a stateless VLESS adapter")
	}
}

func TestReopenFailureDoesNotUseOldTransport(t *testing.T) {
	p := &mobileTransport{reopen: func() (outbound.ProxyAdapter, error) { return nil, errors.New("sensitive fixture detail") }}
	defer p.Close()
	if c, err := p.DialContext(context.Background(), &C.Metadata{}); c != nil || err != errReopenTransport {
		t.Fatal("failed to reject an unavailable transport with a safe error")
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := p.DialContext(ctx, &C.Metadata{}); err != context.Canceled {
		t.Fatal("rebuilt for a canceled request")
	}
}

// A local TLS sink accepts bytes but never forwards them. This tests the
// real AnyTLS idle pool, not remote authentication or endpoint reachability.
func TestAnyTLSLoopbackReusesOnlyWithinPhysicalPath(t *testing.T) {
	fixture := httptest.NewTLSServer(http.NotFoundHandler())
	defer fixture.Close()
	listener, err := tls.Listen("tcp", "127.0.0.1:0", &tls.Config{Certificates: fixture.TLS.Certificates})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	var accepts atomic.Int32
	ended := make(chan int32, 4)
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			number := accepts.Add(1)
			go func() {
				defer conn.Close()
				_ = conn.SetDeadline(time.Now().Add(8 * time.Second))
				_, _ = io.Copy(io.Discard, conn)
				ended <- number
			}()
		}
	}()
	row := map[string]any{"name": "any", "type": "anytls", "server": "127.0.0.1", "port": listener.Addr().(*net.TCPAddr).Port,
		"password": "fixture", "skip-cert-verify": true}
	proxy, err := adapter.ParseProxy(row)
	if err != nil {
		t.Fatal(err)
	}
	defer proxy.Close()
	clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"any": proxy})
	if len(clients) != 1 {
		t.Fatal("missing installed client")
	}
	identity, _ := proxy.Adapter().MarshalJSON()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	dial := func() {
		t.Helper()
		conn, err := proxy.DialContext(ctx, &C.Metadata{Host: "destination.invalid", DstPort: 443})
		if err != nil {
			t.Fatal(err)
		}
		_ = conn.Close()
	}
	dial()
	dial()
	if accepts.Load() != 1 {
		t.Fatal("ordinary dials did not reuse a healthy session")
	}
	clients.reset()
	select {
	case number := <-ended:
		if number != 1 {
			t.Fatal("wrong socket retired")
		}
	case <-ctx.Done():
		t.Fatal("old idle socket survived handoff")
	}
	dial()
	dial()
	after, _ := proxy.Adapter().MarshalJSON()
	if accepts.Load() != 2 || string(identity) != string(after) {
		t.Fatal("expected one fresh TLS connection and stable logical proxy identity")
	}
}
