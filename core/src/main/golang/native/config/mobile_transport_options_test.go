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
	rows := SnapshotMobileTransportDiagnostics()
	if len(rows) != 1 || !strings.Contains(rows[0], "protocol=anytls phase=tcp_setup result=refused count=2 ") ||
		strings.Contains(rows[0], "fixture") {
		t.Fatal("refusal not reported as two fixed diagnostic attempts")
	}
}
