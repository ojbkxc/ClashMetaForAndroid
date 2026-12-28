package config

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
)

// Use inert local fixtures and check the complete canonical map, not just
// selected keys; a future app-side optimizer must not silently replace
// a provider's transport options or disable certificate verification.
func TestCanonicalProviderTransportOptionsPreserved(t *testing.T) {
	key := base64.RawURLEncoding.EncodeToString(append([]byte{9}, make([]byte, 31)...))
	for _, tc := range []struct {
		name string
		kind C.AdapterType
		raw  map[string]any
	}{
		{"hy2", C.Hysteria2, map[string]any{
			"name": "fixture", "type": "hysteria2", "server": "fixture.invalid",
			"port": 443, "ports": "443", "password": "fixture",
			"obfs": "salamander", "obfs-password": "fixture",
			"up": "25 Mbps", "down": "100 Mbps",
			"skip-cert-verify": false, "sni": "fixture.invalid",
		}},
		{"vless-reality-vision", C.Vless, map[string]any{
			"name": "fixture", "type": "vless", "server": "fixture.invalid", "port": 443,
			"uuid": "11111111-1111-1111-1111-111111111111", "tls": true,
			"flow": "xtls-rprx-vision", "client-fingerprint": "chrome",
			"network": "tcp", "servername": "fixture.invalid",
			"reality-opts": map[string]any{"public-key": key}, "skip-cert-verify": false,
		}},
		{"vless-xhttp", C.Vless, map[string]any{
			"name": "fixture", "type": "vless", "server": "fixture.invalid", "port": 443,
			"uuid": "11111111-1111-1111-1111-111111111111", "tls": true,
			"network": "xhttp", "xhttp-opts": map[string]any{"path": "/fixture"},
			"servername": "fixture.invalid", "skip-cert-verify": false,
		}},
		{"vless-ws", C.Vless, map[string]any{
			"name": "fixture", "type": "vless", "server": "fixture.invalid", "port": 443,
			"uuid": "11111111-1111-1111-1111-111111111111", "tls": true,
			"network": "ws", "ws-opts": map[string]any{"path": "/fixture"},
			"servername": "fixture.invalid", "skip-cert-verify": false,
		}},
		{"anytls", C.AnyTLS, map[string]any{
			"name": "fixture", "type": "anytls", "server": "fixture.invalid",
			"port": 443, "password": "fixture", "udp": false,
			"idle-session-check-interval": 15, "idle-session-timeout": 30,
			"disable-reuse": true, "min-idle-session": 0,
			"skip-cert-verify": false, "sni": "fixture.invalid",
		}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			before, err := json.Marshal(tc.raw)
			if err != nil {
				t.Fatal(err)
			}
			raw := &config.RawConfig{ProxyProvider: map[string]map[string]any{
				"fixture": {"type": "inline", "payload": []map[string]any{tc.raw}},
			}}
			if err := patchProxies(raw, ""); err != nil {
				t.Fatal(err)
			}
			after, err := json.Marshal(tc.raw)
			if err != nil {
				t.Fatal(err)
			}
			if !bytes.Equal(before, after) {
				t.Fatal("canonical provider transport options changed")
			}

			// The pinned adapter constructor consumes the map. No dial is
			// made and the new client is immediately discarded.
			proxy, err := adapter.ParseProxy(tc.raw, adapter.WithDialerForAPI(&blockedValidationDialer{}))
			if err != nil {
				t.Fatal(err)
			}
			defer proxy.Close()
			if proxy.Type() != tc.kind {
				t.Fatal("unexpected adapter type")
			}
		})
	}
}
