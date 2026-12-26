package config

import (
	"testing"

	"github.com/metacubex/mihomo/adapter"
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
