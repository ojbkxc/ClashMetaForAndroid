package config

import (
	"context"
	"errors"
	"net"
	"net/netip"
	"strings"
	"sync/atomic"
	"syscall"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	C "github.com/metacubex/mihomo/constant"
)

func TestMobileTransportAvoidsReparsingNestedAliases(t *testing.T) {
	for _, kind := range []string{"anytls", "hysteria2"} {
		for _, options := range []map[string]any{
			{"enable": false, "query-server-name": "fixture.invalid"},
			// No canonical spelling for query-server-name. The decoder
			// accepts either alias on a first parse; a second pass must
			// never choose a different value for the replacement client.
			{"enable": false, "QUERY_SERVER_NAME": "a.invalid", "Query_Server_Name": "b.invalid"},
		} {
			row := map[string]any{
				"name": "fixture", "type": kind, "server": "fixture.invalid",
				"port": 443, "password": "fixture", "ech-opts": options,
			}
			proxy, err := adapter.ParseProxy(row)
			if err != nil {
				t.Fatal("valid upstream adapter fixture failed")
			}
			original := proxy.Adapter()
			clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"fixture": proxy})
			_, canonical := options["query-server-name"]
			if canonical {
				if len(clients) != 1 || proxy.Adapter() == original {
					t.Error("canonical adapter stopped receiving mobile handling")
				}
			} else if len(clients) != 0 || proxy.Adapter() != original {
				t.Error("ambiguous nested provider fields were reparsed")
			}
			_ = proxy.Close()
		}
	}

	// Mixed YAML representation and arrays must not hide an alias.
	if canonicalTransportOptions(map[string]any{"outer": []any{map[any]any{"CLIENT_KEY": "fixture"}}}) {
		t.Fatal("nested noncanonical field was not detected")
	}
}

type refusedTransportDialer struct { attempts atomic.Int32 }

func (d *refusedTransportDialer) DialContext(context.Context, string, string) (net.Conn, error) {
	d.attempts.Add(1)
	return nil, syscall.ECONNREFUSED
}

func (d *refusedTransportDialer) ListenPacket(context.Context, string, string, netip.AddrPort) (net.PacketConn, error) {
	d.attempts.Add(1)
	return nil, syscall.ECONNREFUSED
}

// Actual AnyTLS session factory + installed wrapper, but a local fake
// dialer replaces network I/O. A refused socket cannot enter the idle pool.
// Each independent caller gets one attempt from this adapter layer.
func TestAnyTLSRefusalIsTypedAndNoAdditionalAdapterRetry(t *testing.T) {
	previous := setupFailures.Load()
	defer setupFailures.Store(previous)
	ClearMobileTransportDiagnostics()
	dialer := &refusedTransportDialer{}
	row := map[string]any{
		"name": "fixture", "type": "anytls", "server": "fixture.invalid",
		"port": 443, "password": "fixture",
	}
	p, err := adapter.ParseProxy(row, adapter.WithDialerForAPI(dialer))
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	if clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"fixture": p}); len(clients) != 1 {
		t.Fatal("mobile wrapper missing")
	}
	for i := 0; i < 2; i++ {
		conn, err := p.DialContext(context.Background(), &C.Metadata{Host: "destination.invalid", DstPort: 443})
		if conn != nil || !errors.Is(err, syscall.ECONNREFUSED) || dialer.attempts.Load() != int32(i+1) {
			t.Fatal("refusal changed category, was retried, or produced a connection")
		}
	}
	rows := setupFailures.Load().snapshot()
	if len(rows) != 2 || !strings.Contains(rows[1], "protocol=anytls phase=connect result=refused count=2 ") || !strings.Contains(rows[0], "protocol=anytls phase=tcp_setup result=refused count=2 ") ||
		strings.Contains(rows[0], "fixture") {
		t.Fatal("refusal not reported as two fixed diagnostic attempts")
	}
}

type typedVlessTestDialer struct {
	attempts atomic.Int32
	err error
}

func (d *typedVlessTestDialer) DialContext(context.Context, string, string) (net.Conn, error) {
	d.attempts.Add(1)
	return nil, d.err
}

func (d *typedVlessTestDialer) ListenPacket(context.Context, string, string, netip.AddrPort) (net.PacketConn, error) {
	d.attempts.Add(1)
	return nil, d.err
}

// Use the exact pinned VLESS parser and adapter with the local diagnostic
// error-chain patch. No real network I/O or credentials. A typed dialer
// failure must remain typed across VLESS's error formatting and the
// mobile wrapper and be attributed to this protocol's setup operation.
func TestVlessTypedFailuresReachTransportDiagnostics(t *testing.T) {
	previous := setupFailures.Load()
	defer setupFailures.Store(previous)
	for _, tc := range []struct {
		label string
		err error
	}{
		{"refused", syscall.ECONNREFUSED},
		{"timeout", context.DeadlineExceeded},
	} {
		t.Run(tc.label, func(t *testing.T) {
			ClearMobileTransportDiagnostics()
			dialer := &typedVlessTestDialer{err: tc.err}
			row := map[string]any{
				"name": "fixture", "type": "vless", "server": "fixture.invalid",
				"port": 443, "uuid": "11111111-1111-4111-8111-111111111111",
				"network": "tcp", "udp": true,
			}
			p, err := adapter.ParseProxy(row, adapter.WithDialerForAPI(dialer))
			if err != nil {
				t.Fatal("valid VLESS adapter fixture failed")
			}
			defer p.Close()
			if clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"fixture": p}); len(clients) != 1 {
				t.Fatal("mobile wrapper missing")
			}

			c, err := p.DialContext(context.Background(), &C.Metadata{Host: "destination.invalid", DstPort: 443})
			if c != nil || !errors.Is(err, tc.err) || dialer.attempts.Load() != 1 {
				t.Fatal("typed TCP failure was flattened, retried or returned a connection")
			}
			want := p.Addr() + " connect error: " + tc.err.Error()
			if err.Error() != want {
				t.Fatal("wrapping changed the adapter error text")
			}

			pc, err := p.ListenPacketContext(context.Background(), &C.Metadata{
				NetWork: C.UDP, DstIP: netip.MustParseAddr("192.0.2.42"), DstPort: 443,
			})
			if pc != nil || !errors.Is(err, tc.err) || dialer.attempts.Load() != 2 {
				t.Fatal("typed UDP failure was flattened, retried or returned a connection")
			}
			if err.Error() != want {
				t.Fatal("wrapping changed the adapter error text")
			}
			rows := setupFailures.Load().snapshot()
			got := strings.Join(rows, "\n")
			for _, phase := range []string{"tcp_setup", "udp_setup"} {
				if !strings.Contains(got, "protocol=vless phase="+phase+" result="+tc.label+" count=1 ") {
					t.Fatal("typed failure did not reach protocol-specific diagnostics")
				}
			}
			if len(rows) != 3 || !strings.Contains(got, "protocol=vless phase=connect result="+tc.label+" count=2 ") || strings.Contains(got, "fixture") || strings.Contains(got, "destination") {
				t.Fatal("diagnostic counter leaked identifiers or misattributed failure")
			}
		})
	}
}
