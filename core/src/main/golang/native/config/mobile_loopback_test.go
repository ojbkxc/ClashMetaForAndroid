package config

import (
	"context"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/sing-quic/hysteria2"
	"github.com/metacubex/sing-vmess/vless"
	"github.com/metacubex/sing/common/logger"
	M "github.com/metacubex/sing/common/metadata"
	N "github.com/metacubex/sing/common/network"
	"github.com/metacubex/tls"
)

// Use the pinned protocol implementation on loopback only. The handler
// never resolves a destination or opens an onward socket.
type loopbackEcho struct{}

func (loopbackEcho) NewConnection(_ context.Context, conn net.Conn, _ M.Metadata) error {
	defer conn.Close()
	var b [1]byte
	if _, err := io.ReadFull(conn, b[:]); err != nil {
		return err
	}
	_, err := conn.Write(b[:])
	return err
}

func (loopbackEcho) NewPacketConnection(_ context.Context, conn N.PacketConn, _ M.Metadata) error {
	return conn.Close()
}

func exchangeLocalByte(t *testing.T, ctx context.Context, proxy C.Proxy, n byte) {
	t.Helper()
	c, err := proxy.DialContext(ctx, &C.Metadata{Host: "destination.invalid", DstPort: 443})
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	deadline, _ := ctx.Deadline()
	_ = c.SetDeadline(deadline)
	if _, err := c.Write([]byte{n}); err != nil {
		t.Fatal(err)
	}
	var got [1]byte
	if _, err := io.ReadFull(c, got[:]); err != nil || got[0] != n {
		t.Fatal("loopback transfer failed", err)
	}
}

func TestHy2LoopbackNewQUICSessionAfterHandoff(t *testing.T) {
	fixture := httptest.NewTLSServer(http.NotFoundHandler())
	defer fixture.Close()
	testCert := fixture.TLS.Certificates[0]
	cert := &tls.Certificate{Certificate: testCert.Certificate, PrivateKey: testCert.PrivateKey}
	var handshakes atomic.Int32
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	server, err := hysteria2.NewService[string](hysteria2.ServiceOptions{
		Context: ctx, Logger: logger.NOP(), Handler: loopbackEcho{},
		TLSConfig: &tls.Config{GetCertificate: func(*tls.ClientHelloInfo) (*tls.Certificate, error) {
			handshakes.Add(1)
			return cert, nil
		}},
	})
	if err != nil {
		t.Fatal(err)
	}
	server.UpdateUsers([]string{"local"}, []string{"fixture"})
	udp, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer udp.Close()
	if err := server.Start(udp); err != nil {
		t.Fatal(err)
	}
	defer server.Close()
	row := map[string]any{"type": "hysteria2", "name": "hy2", "server": "127.0.0.1",
		"port": udp.LocalAddr().(*net.UDPAddr).Port, "password": "fixture", "skip-cert-verify": true}
	proxy, err := adapter.ParseProxy(row)
	if err != nil {
		t.Fatal(err)
	}
	defer proxy.Close()
	clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"hy2": proxy})

	exchangeLocalByte(t, ctx, proxy, 1)
	exchangeLocalByte(t, ctx, proxy, 2)
	if handshakes.Load() != 1 {
		t.Fatal("ordinary streams lost QUIC reuse")
	}
	clients.reset()
	if handshakes.Load() != 1 {
		t.Fatal("handoff initiated unsolicited traffic")
	}
	exchangeLocalByte(t, ctx, proxy, 3)
	exchangeLocalByte(t, ctx, proxy, 4)
	if handshakes.Load() != 2 {
		t.Fatal("expected one fresh QUIC session")
	}
}

func (loopbackEcho) NewError(context.Context, error) {}

// Exercise a real local VLESS TCP stream on either side of a reset. The
// Reality fixture is covered separately by the offline import test.
func TestVlessLoopbackAcrossHandoff(t *testing.T) {
	const id = "11111111-1111-4111-8111-111111111111"
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	fixture := httptest.NewTLSServer(http.NotFoundHandler())
	defer fixture.Close()
	cert := fixture.TLS.Certificates[0]
	listener, err := tls.Listen("tcp", "127.0.0.1:0", &tls.Config{Certificates: []tls.Certificate{{Certificate: cert.Certificate, PrivateKey: cert.PrivateKey}}})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	service := vless.NewService[string](logger.NOP(), loopbackEcho{})
	service.UpdateUsers([]string{"fixture"}, []string{id}, []string{""})
	go func() {
		for {
			c, err := listener.Accept()
			if err != nil {
				return
			}
			deadline, _ := ctx.Deadline()
			_ = c.SetDeadline(deadline)
			_ = service.NewConnection(ctx, c, M.Metadata{})
			_ = c.Close()
		}
	}()
	row := map[string]any{"type": "vless", "name": "v", "uuid": id, "server": "127.0.0.1", "port": listener.Addr().(*net.TCPAddr).Port,
		"tls": true, "skip-cert-verify": true}
	proxy, err := adapter.ParseProxy(row)
	if err != nil {
		t.Fatal(err)
	}
	defer proxy.Close()
	clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"v": proxy})
	if len(clients) != 1 {
		t.Fatal("missing VLESS path guard")
	}
	exchangeLocalByte(t, ctx, proxy, 1)
	clients.reset()
	exchangeLocalByte(t, ctx, proxy, 2)
}
