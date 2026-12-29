package config

import (
	"context"
	"crypto/ecdh"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"io"
	"log"
	"net"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/listener/sing_vless"
	"github.com/metacubex/mihomo/transport/anytls/padding"
	"github.com/metacubex/mihomo/transport/anytls/session"
	"github.com/metacubex/sing-quic/hysteria2"
	"github.com/metacubex/sing-vmess/vless"
	"github.com/metacubex/sing/common/logger"
	M "github.com/metacubex/sing/common/metadata"
	N "github.com/metacubex/sing/common/network"
	"github.com/metacubex/tls"
	utls "github.com/metacubex/utls"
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
	t.Run("standard", func(t *testing.T) { checkHy2Loopback(t, "") })
	t.Run("salamander", func(t *testing.T) { checkHy2Loopback(t, "fixture-only") })
}

func checkHy2Loopback(t *testing.T, obfsPassword string) {
	fixture := httptest.NewTLSServer(http.NotFoundHandler())
	defer fixture.Close()
	testCert := fixture.TLS.Certificates[0]
	cert := &tls.Certificate{Certificate: testCert.Certificate, PrivateKey: testCert.PrivateKey}
	var handshakes atomic.Int32
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	server, err := hysteria2.NewService[string](hysteria2.ServiceOptions{
		Context: ctx, Logger: logger.NOP(), Handler: loopbackEcho{},
		SalamanderPassword: obfsPassword,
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
	if obfsPassword != "" {
		row["obfs"], row["obfs-password"] = "salamander", obfsPassword
	}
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

// Exercise a real local VLESS TCP stream on either side of a reset.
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

// Both ends of REALITY and its TLS target are local. Do not resolve the
// test name or reuse production keys, destinations or subscription data.
func TestVlessRealityVisionLoopback(t *testing.T) {
	const id = "11111111-1111-4111-8111-111111111111"
	const host, flow = "fixture.invalid", "xtls-rprx-vision"
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	target := httptest.NewUnstartedServer(http.NotFoundHandler())
	target.EnableHTTP2 = true
	// The REALITY server needs the target's initial TLS flight only.
	target.Config.ErrorLog = log.New(io.Discard, "", 0)
	target.StartTLS()
	defer target.Close()
	key, err := ecdh.X25519().GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	deadline, _ := ctx.Deadline()
	conf := &utls.RealityConfig{
		PrivateKey: key.Bytes(), ServerNames: map[string]bool{host: true},
		ShortIds: map[[8]byte]bool{{1}: true},
		DialContext: func(_ context.Context, _, _ string) (net.Conn, error) {
			return (&net.Dialer{Deadline: deadline}).DialContext(ctx, "tcp", target.Listener.Addr().String())
		},
	}
	conf.SessionTicketsDisabled = true
	service := sing_vless.NewService[string](loopbackEcho{})
	service.UpdateUsers([]string{"fixture"}, []string{id}, []string{flow})
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			_ = conn.SetDeadline(deadline)
			if secured, err := utls.RealityServer(ctx, conn, conf); err == nil {
				_ = service.NewConnection(ctx, secured, M.Metadata{})
			}
			_ = conn.Close()
		}
	}()
	row := map[string]any{"type": "vless", "name": "v", "uuid": id, "server": "127.0.0.1",
		"port": listener.Addr().(*net.TCPAddr).Port, "tls": true, "servername": host,
		"client-fingerprint": "chrome", "flow": flow, "reality-opts": map[string]any{
			"public-key": base64.RawURLEncoding.EncodeToString(key.PublicKey().Bytes()), "short-id": "01"}}
	if err := validateRealityRow(row); err != nil {
		t.Fatal(err)
	}
	proxy, err := adapter.ParseProxy(row)
	if err != nil {
		t.Fatal(err)
	}
	defer proxy.Close()
	clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"v": proxy})
	if len(clients) != 1 {
		t.Fatal("missing VLESS path guard")
	}
	previous := setupFailures.Load()
	defer setupFailures.Store(previous)
	ClearMobileTransportDiagnostics()
	exchangeLocalByte(t, ctx, proxy, 1)
	clients.reset()
	exchangeLocalByte(t, ctx, proxy, 2)
	stats := &setupFailures.Load().buckets[setupProtocol(C.Vless)]
	for _, op := range []setupOperation{setupConnect, setupReality, setupStream, setupTCP} {
		if stats[op][setupOK].count.Load() != 2 {
			t.Fatal("missing successful stage", operationNames[op])
		}
	}
}

// Complete a local AnyTLS session including the address frame and a reply.
// Verify reuse and retirement by observing both ends of each TLS connection.
func TestAnyTLSLoopbackStreamAcrossHandoff(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	deadline, _ := ctx.Deadline()
	fixture := httptest.NewTLSServer(http.NotFoundHandler())
	defer fixture.Close()
	cert := fixture.TLS.Certificates[0]
	listener, err := tls.Listen("tcp4", "127.0.0.1:0", &tls.Config{Certificates: []tls.Certificate{{Certificate: cert.Certificate, PrivateKey: cert.PrivateKey}}})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	var accepts atomic.Int32
	const secret = "local-test"
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			accepts.Add(1)
			_ = conn.SetDeadline(deadline)
			var password [sha256.Size]byte
			var pad uint16
			if _, err := io.ReadFull(conn, password[:]); err != nil || password != sha256.Sum256([]byte(secret)) ||
				binary.Read(conn, binary.BigEndian, &pad) != nil {
				conn.Close()
				continue
			}
			if _, err := io.CopyN(io.Discard, conn, int64(pad)); err != nil {
				conn.Close()
				continue
			}
			var pads atomic.Pointer[padding.PaddingFactory]
			pads.Store(padding.NewPaddingFactory(padding.DefaultPaddingScheme))
			server := session.NewServerSession(conn, func(s *session.Stream) {
				defer s.Close()
				dest, err := M.SocksaddrSerializer.ReadAddrPort(s)
				if err != nil || dest.Fqdn != "destination.invalid" || dest.Port != 443 || s.HandshakeSuccess() != nil {
					return
				}
				_ = (loopbackEcho{}).NewConnection(ctx, s, M.Metadata{})
			}, &pads)
			server.Run()
		}
	}()
	row := map[string]any{"type": "anytls", "name": "a", "server": "127.0.0.1",
		"port": listener.Addr().(*net.TCPAddr).Port, "password": secret, "skip-cert-verify": true}
	proxy, err := adapter.ParseProxy(row)
	if err != nil {
		t.Fatal(err)
	}
	defer proxy.Close()
	clients := prepareMobileTransports([]map[string]any{row}, map[string]C.Proxy{"a": proxy})
	if len(clients) != 1 {
		t.Fatal("missing AnyTLS path guard")
	}
	previous := setupFailures.Load()
	defer setupFailures.Store(previous)
	ClearMobileTransportDiagnostics()
	for path := 0; path < 2; path++ {
		if path != 0 {
			clients.reset()
		}
		exchangeLocalByte(t, ctx, proxy, byte(2*path+1))
		exchangeLocalByte(t, ctx, proxy, byte(2*path+2))
		if accepts.Load() != int32(path+1) {
			t.Fatal("expected one connection per path")
		}
	}
	stats := &setupFailures.Load().buckets[setupProtocol(C.AnyTLS)]
	if stats[setupTLS][setupOK].count.Load() != 2 || stats[setupReuse][setupOK].count.Load() != 2 {
		t.Fatal("unexpected TLS or reuse count")
	}
}
