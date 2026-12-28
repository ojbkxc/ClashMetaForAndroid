package config

import (
	"encoding/base64"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/common/structure"
	"github.com/metacubex/mihomo/config"
)

func TestPatchProxies_VLESSRealityAndLegacyAlias(t *testing.T) {
	cfg := &config.RawConfig{
		Proxy: []map[string]any{
			{
				"name":         "vless-legacy",
				"type":         "vless",
				"server":       "1.2.3.4",
				"server-name":  "example.com",
				"reality-opts": map[string]any{"public-key": "abc123"},
			},
			{
				"name":               "vless-explicit-fp",
				"type":               "VLESS",
				"server":             "1.2.3.4",
				"sni":                "sni.example.com",
				"client-fingerprint": "firefox",
				"reality-opts":       map[string]any{"public-key": "xyz789"},
			},
		},
	}

	if err := patchProxies(cfg, ""); err != nil {
		t.Fatalf("patchProxies failed: %v", err)
	}

	p0 := cfg.Proxy[0]
	if got := p0["servername"]; got != "example.com" {
		t.Fatalf("expected servername=example.com, got %v", got)
	}
	if got := p0["tls"]; got != true {
		t.Fatalf("expected tls=true for reality, got %v", got)
	}
	if got := p0["client-fingerprint"]; got != "chrome" {
		t.Fatalf("expected default client-fingerprint=chrome, got %v", got)
	}

	p1 := cfg.Proxy[1]
	if got := p1["servername"]; got != "sni.example.com" {
		t.Fatalf("expected servername=sni.example.com, got %v", got)
	}
	if got := p1["client-fingerprint"]; got != "firefox" {
		t.Fatalf("expected explicit client-fingerprint=firefox preserved, got %v", got)
	}
}

func TestPatchProxies_VLESSRespectsGlobalFingerprint(t *testing.T) {
	cfg := &config.RawConfig{
		GlobalClientFingerprint: "safari",
		Proxy: []map[string]any{
			{
				"name":         "vless-global-fp",
				"type":         "vless",
				"reality-opts": map[string]any{"public-key": "abc123"},
			},
		},
	}

	if err := patchProxies(cfg, ""); err != nil {
		t.Fatalf("patchProxies failed: %v", err)
	}

	if got := cfg.Proxy[0]["client-fingerprint"]; got != "safari" {
		t.Fatalf("expected global client-fingerprint=safari, got %v", got)
	}
}

func TestPatchProxies_Hysteria2AndAnyTLS(t *testing.T) {
	cfg := &config.RawConfig{
		Proxy: []map[string]any{
			{
				"name":          "hy2-none-obfs",
				"type":          "hysteria2",
				"servername":    "hy2.example.com",
				"obfs":          "none",
				"obfs-password": "secret",
			},
			{
				"name":          "hy2-salamander",
				"type":          "hysteria2",
				"server-name":   "hy2b.example.com",
				"obfs":          "salamander",
				"obfs-password": "keep",
			},
			{
				"name":        "anytls-node",
				"type":        "anytls",
				"server-name": "any.example.com",
			},
		},
	}

	if err := patchProxies(cfg, ""); err != nil {
		t.Fatalf("patchProxies failed: %v", err)
	}

	p0 := cfg.Proxy[0]
	if got := p0["sni"]; got != "hy2.example.com" {
		t.Fatalf("expected hy2 sni=hy2.example.com, got %v", got)
	}
	if _, exists := p0["obfs"]; exists {
		t.Fatalf("expected obfs=none to be removed")
	}
	if _, exists := p0["obfs-password"]; exists {
		t.Fatalf("expected obfs-password to be removed with obfs=none")
	}

	p1 := cfg.Proxy[1]
	if got := p1["sni"]; got != "hy2b.example.com" {
		t.Fatalf("expected hy2 sni=hy2b.example.com, got %v", got)
	}
	if got := p1["obfs"]; got != "salamander" {
		t.Fatalf("expected obfs=salamander preserved, got %v", got)
	}

	p2 := cfg.Proxy[2]
	if got := p2["sni"]; got != "any.example.com" {
		t.Fatalf("expected anytls sni=any.example.com, got %v", got)
	}
}

func TestPatchProxies_InlineProxyProviderPayload(t *testing.T) {
	inlineProxy := map[string]any{
		"name":         "inline-vless",
		"type":         "vless",
		"server-name":  "inline.example.com",
		"reality-opts": map[string]any{"public-key": "pub"},
	}
	cfg := &config.RawConfig{
		ProxyProvider: map[string]map[string]any{
			"inline-provider": {
				"type":    "inline",
				"payload": []any{inlineProxy},
			},
		},
	}

	if err := patchProxies(cfg, ""); err != nil {
		t.Fatalf("patchProxies failed: %v", err)
	}

	if got := inlineProxy["servername"]; got != "inline.example.com" {
		t.Fatalf("expected inline servername=inline.example.com, got %v", got)
	}
	if got := inlineProxy["tls"]; got != true {
		t.Fatalf("expected inline tls=true, got %v", got)
	}
	if got := inlineProxy["client-fingerprint"]; got != "chrome" {
		t.Fatalf("expected inline client-fingerprint=chrome, got %v", got)
	}
}

func TestParseProxy_TuicSS2022TrojanGRPC(t *testing.T) {
	cfg := &config.RawConfig{
		Proxy: []map[string]any{
			{
				"name":                  "tuic-v5",
				"type":                  "tuic",
				"server":                "tuic.example.com",
				"port":                  443,
				"uuid":                  "11111111-1111-1111-1111-111111111111",
				"password":              "secret",
				"servername":            "tuic-sni.example.com",
				"congestion-controller": "bbr",
				"udp-relay-mode":        "native",
				"alpn":                  []string{"h3"},
			},
			{
				"name":     "ss-2022",
				"type":     "ss",
				"server":   "ss.example.com",
				"port":     8388,
				"cipher":   "2022-blake3-aes-128-gcm",
				"password": "AAAAAAAAAAAAAAAAAAAAAA==",
				"udp":      true,
			},
			{
				"name":        "trojan-grpc",
				"type":        "trojan",
				"server":      "trojan.example.com",
				"port":        443,
				"password":    "trojan-pass",
				"server-name": "trojan-sni.example.com",
				"network":     "grpc",
				"grpc-opts": map[string]any{
					"grpc-service-name": "grpc-svc",
				},
			},
		},
	}

	if err := patchProxies(cfg, ""); err != nil {
		t.Fatalf("patchProxies failed: %v", err)
	}

	if got := cfg.Proxy[0]["sni"]; got != "tuic-sni.example.com" {
		t.Fatalf("expected tuic sni=tuic-sni.example.com, got %v", got)
	}
	if got := cfg.Proxy[2]["sni"]; got != "trojan-sni.example.com" {
		t.Fatalf("expected trojan sni=trojan-sni.example.com, got %v", got)
	}

	for _, raw := range cfg.Proxy {
		proxy, err := adapter.ParseProxy(raw)
		if err != nil {
			t.Fatalf("adapter.ParseProxy(%s) failed: %v", raw["name"], err)
		}
		if proxy == nil {
			t.Fatalf("adapter.ParseProxy(%s) returned nil", raw["name"])
		}
	}
}

func TestPatchProxies_ProtocolTypesParseAndExplicitOptionsSurvive(t *testing.T) {
	hy := map[string]any{
		"name": "hy2-provider", "type": "HY2", "server": "hy.example.test", "port": 443,
		"password": "fixture", "up": "25 Mbps", "down": "100 Mbps", "obfs": " SALAMANDER ",
		"obfs-password": "unchanged", "bbr-profile": "conservative", "udp-mtu": 1200,
		"skip-cert-verify": false, "ip-version": "ipv4",
	}
	va := map[string]any{
		"name": "vless-provider", "type": " VLESS ", "server": "v.example.test", "port": 443,
		"uuid": "11111111-1111-1111-1111-111111111111", "tls": true, "udp": false,
		"network": "ws", "ws-opts": map[string]any{"path": "/fixture"},
		"client-fingerprint": "chrome", "skip-cert-verify": false, "ip-version": "ipv4",
	}
	at := map[string]any{
		"name": "anytls-provider", "type": "ANYTLS", "server": "a.example.test", "port": 443,
		"password": "fixture", "idle-session-check-interval": 15, "idle-session-timeout": 30,
		"min-idle-session": 0, "disable-reuse": true, "udp": false,
		"skip-cert-verify": false, "client-fingerprint": "chrome",
	}
	cfg := &config.RawConfig{
		Proxy: []map[string]any{hy, va},
		ProxyProvider: map[string]map[string]any{
			"inline": {"type":"inline", "payload": []map[string]any{at}},
		},
	}
	if err := patchProxies(cfg, ""); err != nil {
		t.Fatal(err)
	}
	if hy["type"] != "hysteria2" || hy["obfs"] != "salamander" ||
		hy["up"] != "25 Mbps" || hy["down"] != "100 Mbps" || hy["obfs-password"] != "unchanged" ||
		hy["bbr-profile"] != "conservative" || hy["udp-mtu"] != 1200 || hy["skip-cert-verify"] != false ||
		hy["ip-version"] != "ipv4" {
		t.Fatal("Hysteria2 options changed unexpectedly")
	}
	if va["type"] != "vless" || va["udp"] != false || va["network"] != "ws" ||
		va["ws-opts"].(map[string]any)["path"] != "/fixture" || va["skip-cert-verify"] != false ||
		va["ip-version"] != "ipv4" || va["client-fingerprint"] != "chrome" {
		t.Fatal("VLESS options changed unexpectedly")
	}
	if at["type"] != "anytls" || at["idle-session-check-interval"] != 15 ||
		at["idle-session-timeout"] != 30 || at["min-idle-session"] != 0 ||
		at["disable-reuse"] != true || at["udp"] != false || at["skip-cert-verify"] != false ||
		at["client-fingerprint"] != "chrome" {
		t.Fatal("AnyTLS options changed unexpectedly")
	}
	for _, raw := range []map[string]any{hy, va, at} {
		proxy, err := adapter.ParseProxy(raw)
		if err != nil || proxy == nil {
			t.Fatalf("normalized type %v failed to parse: %v", raw["type"], err)
		}
	}
}

func TestPatchProxies_ExplicitMalformedOrContradictoryFieldsAreNotHidden(t *testing.T) {
	proxy := map[string]any{
		"type": "vless", "tls": false,
		"reality-opts": map[string]any{"public-key": "fixture"},
		"client-fingerprint": 123,
		"servername": true, "sni": "alias.example.test",
		"smux": map[string]any{"enabled": false},
	}
	patchProxyMap(proxy, "chrome")
	if proxy["tls"] != false || proxy["client-fingerprint"] != 123 || proxy["servername"] != true ||
		proxy["smux"].(map[string]any)["enabled"] != false {
		t.Fatal("explicit provider field was silently replaced")
	}
}

// The actual pinned adapter requires TLS when a Reality public key is
// configured. The compatibility patch must not conceal an explicit false
// or invalid value merely because the provider uses a decoder alias.
func TestPatchProxiesRealityAuthoredTLSAliasReachesValidation(t *testing.T) {
	key := base64.RawURLEncoding.EncodeToString(append([]byte{9}, make([]byte, 31)...))
	for _, tc := range []struct {
		name string
		value any
	}{
		{"disabled", false},
		{"invalid", "not-a-bool"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			row := map[string]any{
				"name": "fixture", "type": "vless", "server": "fixture.invalid", "port": 443,
				"uuid": "11111111-1111-4111-8111-111111111111", "TLS": tc.value,
				"reality-opts": map[string]any{"public-key": key}, "Client_Fingerprint": "chrome",
			}
			if p, err := adapter.ParseProxy(row); err == nil {
				_ = p.Close()
				t.Fatal("fixture must fail upstream validation")
			}
			patchProxyMap(row, "safari")
			if _, exists := row["tls"]; exists || row["TLS"] != tc.value {
				t.Fatal("compatibility patch overrode authored TLS alias")
			}
			if _, exists := row["client-fingerprint"]; exists || row["Client_Fingerprint"] != "chrome" {
				t.Fatal("compatibility patch overrode authored fingerprint alias")
			}
			if p, err := adapter.ParseProxy(row); err == nil {
				_ = p.Close()
				t.Fatal("compatibility patch concealed invalid authored TLS configuration")
			}
		})
	}
}

func TestPatchProxiesPreservesPinnedDecoderFieldPrecedence(t *testing.T) {
	decoder := structure.NewDecoder(structure.Option{TagName: "proxy", WeaklyTypedInput: true, KeyReplacer: structure.DefaultKeyReplacer})
	vless := map[string]any{
		"name": "fixture", "type": "vless", "server": "fixture.invalid", "port": 443,
		"uuid": "11111111-1111-4111-8111-111111111111",
		"TLS": true, "SERVERNAME": "authored.invalid", "sni": "legacy.invalid",
		"Client_Fingerprint": "chrome", "reality-opts": map[string]any{"public-key": "fixture"},
	}
	patchProxyMap(vless, "safari")
	var v outbound.VlessOption
	if err := decoder.Decode(vless, &v); err != nil || !v.TLS || v.ServerName != "authored.invalid" || v.ClientFingerprint != "chrome" {
		t.Fatal("VLESS authored values lost decoder precedence")
	}
	for _, kind := range []string{"anytls", "hysteria2"} {
		row := map[string]any{"type": kind, "SNI": "authored.invalid", "servername": "legacy.invalid"}
		patchProxyMap(row, "")
		if _, ok := row["sni"]; ok || row["SNI"] != "authored.invalid" {
			t.Fatal("legacy field replaced a decoder-recognized SNI alias")
		}
		// Multiple noncanonical keys are ambiguous in the pinned decoder.
		// Do not pick a new winner by introducing a canonical fallback.
		row["Sni"] = "other.invalid"
		patchProxyMap(row, "")
		if _, ok := row["sni"]; ok {
			t.Fatal("ambiguous aliases were hidden by a new exact key")
		}
		// A deliberately authored exact key already wins even when an alias
		// is also present. Preserve that prior behavior.
		row["sni"] = "exact.invalid"
		patchProxyMap(row, "")
		if row["sni"] != "exact.invalid" || row["SNI"] != "authored.invalid" {
			t.Fatal("exact key precedence changed or an authored alias was deleted")
		}
	}
	// The existing normalization of an explicitly disabled obfs option
	// must not accidentally expose a different case alias after deletion.
	hy := map[string]any{
		"name": "fixture", "type": "hysteria2", "server": "fixture.invalid", "port": 443,
		"password": "fixture", "obfs": "none", "OBFS": "salamander", "obfs-password": "fixture",
	}
	patchProxyMap(hy, "")
	var h outbound.Hysteria2Option
	if err := decoder.Decode(hy, &h); err != nil || h.Obfs != "" || hy["OBFS"] != "salamander" {
		t.Fatal("disabled exact obfs exposed the authored duplicate alias")
	}
	p, err := adapter.ParseProxy(hy)
	if err != nil {
		t.Fatal("disabled canonical obfs did not reach upstream parser")
	}
	_ = p.Close()
}
