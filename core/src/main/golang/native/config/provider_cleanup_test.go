package config

import (
	"context"
	"errors"
	"io"
	"net"
	"net/netip"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
)

type validationProxy struct {
	C.Proxy
	kind   C.AdapterType
	closed int
}

func (p *validationProxy) Type() C.AdapterType { return p.kind }
func (p *validationProxy) Close() error {
	p.closed++
	return nil
}

type validationProvider struct {
	P.ProxyProvider
	members []C.Proxy
	closed  int
}

func (p *validationProvider) Proxies() []C.Proxy { return p.members }
func (p *validationProvider) Close() error {
	p.closed++
	return nil
}

func TestDiscardUnappliedConfigClosesProtocolClientsOnce(t *testing.T) {
	static := &validationProxy{kind: C.AnyTLS}
	vless := &validationProxy{kind: C.Vless}
	hy2 := &validationProxy{kind: C.Hysteria2}
	unrelated := &validationProxy{kind: C.WireGuard}
	existing := &validationProxy{kind: C.AnyTLS}
	compatible := &validationProvider{members: []C.Proxy{static, vless, vless}}
	inline := &validationProvider{members: []C.Proxy{hy2, unrelated}}
	fallback := &validationProvider{members: []C.Proxy{hy2}}
	cfg := &config.Config{
		Proxies: map[string]C.Proxy{
			"static": static, "vless": vless, "static-alias": static,
		},
		Providers: map[string]P.ProxyProvider{
			"default": compatible, "inline": inline, "fallback": fallback,
		},
	}
	discardUnappliedConfig(cfg)
	if static.closed != 1 || vless.closed != 1 || hy2.closed != 1 {
		t.Fatalf("discarded transport clients were not each closed once")
	}
	if compatible.closed != 1 || inline.closed != 1 || fallback.closed != 1 {
		t.Fatal("provider cleanup regressed")
	}
	if existing.closed != 0 || unrelated.closed != 0 {
		t.Fatal("cleanup affected an adapter outside the audited transport set or config")
	}
}

type blockedValidationDialer struct{ attempts int }

var errValidationDial = errors.New("fixture dial blocked")

func (d *blockedValidationDialer) DialContext(context.Context, string, string) (net.Conn, error) {
	d.attempts++
	return nil, errValidationDial
}

func (d *blockedValidationDialer) ListenPacket(context.Context, string, string, netip.AddrPort) (net.PacketConn, error) {
	d.attempts++
	return nil, errValidationDial
}

func TestDiscardUnappliedConfigClosesRealAnyTLSSessionClient(t *testing.T) {
	dialer := &blockedValidationDialer{}
	parse := func(name string) C.Proxy {
		t.Helper()
		p, err := adapter.ParseProxy(map[string]any{
			"name": name, "type": "anytls", "server": "fixture.invalid",
			"port": 443, "password": "fixture", "disable-reuse": false,
		}, adapter.WithDialerForAPI(dialer))
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { _ = p.Close() })
		return p
	}
	discarded := parse("same-label")
	existing := parse("same-label")
	cfg := &config.Config{Proxies: map[string]C.Proxy{"node": discarded}}
	discardUnappliedConfig(cfg)

	metadata := &C.Metadata{Host: "destination.invalid", DstPort: 443}
	// The real pinned AnyTLS client checks its canceled context before
	// attempting any dial. It must be closed, not just unreferenced for GC.
	if _, err := discarded.DialContext(context.Background(), metadata); !errors.Is(err, io.ErrClosedPipe) {
		t.Fatalf("discarded session client is still usable")
	}
	if dialer.attempts != 0 {
		t.Fatal("closed client attempted to dial")
	}
	// The other adapter with the same name (as a possibly installed copy)
	// must not be closed. Its attempt is intercepted by the fake dialer.
	if _, err := existing.DialContext(context.Background(), metadata); !errors.Is(err, errValidationDial) {
		t.Fatal("separate adapter was unexpectedly closed")
	}
	if dialer.attempts != 1 {
		t.Fatal("only the separate adapter should attempt a blocked dial")
	}
}
