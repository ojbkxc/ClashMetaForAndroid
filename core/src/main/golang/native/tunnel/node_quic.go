package tunnel

import (
	"context"
	"time"

	"github.com/metacubex/mihomo/component/ca"
	"github.com/metacubex/mihomo/component/dialer"
	quicdial "github.com/metacubex/mihomo/transport/tuic/common"
	"github.com/metacubex/quic-go"
	"github.com/metacubex/tls"
)

// Do not attempt a "similar" QUIC probe if it could contact a different hop,
// reveal a normally concealed SNI, bypass a pin, or send un-obfuscated traffic.
// Unknown/future settings fail closed. Store only certificate verification name.
func directQUICProfile(raw map[string]any, host string) (nodeTarget, bool) {
	name := host
	for k, v := range raw {
		switch k {
		case "name", "type", "server", "port", "password", "up", "down", "udp", "ip-version":
			// The password is never used or retained.
		case "servername", "server-name":
			// config.patchProxies canonicalizes aliases to sni before this point.
			if _, ok := raw["sni"].(string); !ok {
				return nodeTarget{}, false
			}
		case "sni":
			s, ok := v.(string)
			if !ok {
				return nodeTarget{}, false
			}
			if s != "" {
				name = s
			}
		case "skip-cert-verify":
			if b, ok := v.(bool); !ok || b {
				return nodeTarget{}, false
			}
		case "alpn":
			if !standardH3(v) {
				return nodeTarget{}, false
			}
		default:
			return nodeTarget{}, false
		}
	}
	return nodeTarget{kind: "quic", serverName: name}, true
}

func standardH3(v any) bool {
	switch x := v.(type) {
	case []any:
		return len(x) == 1 && x[0] == "h3"
	case []string:
		return len(x) == 1 && x[0] == "h3"
	default:
		return false
	}
}

func measureQUIC(ctx context.Context, addr string, opts []dialer.Option, name string, path *probeSocketPath) int {
	tlsConfig, err := ca.GetTLSConfig(ca.Option{TLSConfig: &tls.Config{
		ServerName: name, MinVersion: tls.VersionTLS13, NextProtos: []string{"h3"},
	}})
	if err != nil || name == "" {
		observeProbe(ctx, probeUnsupported)
		return unknownDisplayDelay
	}
	return handshakeRTTOnPath(ctx, addr, opts, tlsConfig, path)
}

func handshakeRTT(ctx context.Context, addr string, opts []dialer.Option, tlsConfig *tls.Config) int {
	return handshakeRTTOnPath(ctx, addr, opts, tlsConfig, nil)
}

func handshakeRTTOnPath(ctx context.Context, addr string, opts []dialer.Option, tlsConfig *tls.Config, path *probeSocketPath) int {
	// Uses the same resolver, IP-family choice and protected ListenPacket as
	// a normal direct Hysteria2 adapter. Complete TLS, but never open an h3
	// stream, POST the Hysteria auth password, or request any onward target.
	packetDialer := quicdial.PacketDialer(dialer.NewDialer(opts...))
	if path != nil {
		packetDialer = path
	}
	pc, conn, err := quicdial.DialQuic(ctx, addr, opts, packetDialer, tlsConfig,
		&quic.Config{HandshakeIdleTimeout: nodeConnectTimeout, EnableDatagrams: true}, quicdial.DialQuicOption{})
	if err != nil {
		observeProbe(ctx, classifyProbeError(err, "quic"))
		return unknownDisplayDelay
	}
	defer pc.Close()
	defer conn.CloseWithError(0, "")
	if conn.ConnectionState().TLS.NegotiatedProtocol != "h3" {
		observeProbe(ctx, probeTLS)
		return unknownDisplayDelay
	}
	s := conn.ConnectionStats()
	ms := measuredQUICRTT(s)
	if ms == unknownDisplayDelay {
		observeProbe(ctx, probeNoRTT)
	}
	return ms
}

func measuredQUICRTT(s quic.ConnectionStats) int {
	// This quic-go initializes Latest/Min/SmoothedRTT to 100ms before
	// receiving an ACK. MeanDeviation starts at zero and is populated only
	// by a real UpdateRTT; never surface its synthetic initial estimate.
	if s.PacketsReceived == 0 || s.MeanDeviation <= 0 || s.LatestRTT <= 0 || s.LatestRTT >= time.Duration(unknownDisplayDelay)*time.Millisecond {
		return unknownDisplayDelay
	}
	ms := (s.LatestRTT + time.Millisecond - 1) / time.Millisecond
	if ms >= unknownDisplayDelay {
		return unknownDisplayDelay
	}
	return int(ms)
}
