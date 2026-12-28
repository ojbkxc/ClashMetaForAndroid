package config

import (
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
)

// Full staging import/validation with the observed protocol count, but
// entirely synthetic local endpoint names and credentials. Constructors
// are exercised without applying the config, starting health checks or
// sending traffic. No actual subscription contents are included.
func TestStaticSubscriptionTransportImport(t *testing.T) {
	const host = "fixture.invalid"
	key := base64.RawURLEncoding.EncodeToString(append([]byte{9}, make([]byte, 31)...))
	rows := make([]map[string]any, 0, 22)
	all := make([]string, 0, 22)
	real := make([]string, 0, 19)
	types := make(map[string]C.AdapterType)
	for i := 0; i < 22; i++ {
		name := fmt.Sprintf("transport-fixture-%d", i)
		if i >= 19 {
			name = []string{"剩余流量: 1 GB", "距离下次重置剩余: 2 天", "套餐到期: 2030-01-01"}[i-19]
		}
		row := map[string]any{"name": name, "server": host, "port": 443, "udp": true, "skip-cert-verify": false}
		switch {
		case i < 4 || i >= 19:
			row["type"], row["password"], row["sni"] = "anytls", "fixture", host
			row["skip-cert-verify"], row["client-fingerprint"] = true, "chrome"
			row["alpn"] = []string{"h2", "http/1.1"}
			types[name] = C.AnyTLS
		case i < 15:
			row["type"], row["password"], row["sni"] = "hysteria2", "fixture", host
			row["skip-cert-verify"] = true
			types[name] = C.Hysteria2
			if i < 13 {
				row["obfs"], row["obfs-password"] = "salamander", "fixture"
			}
		default:
			row["type"], row["uuid"] = "vless", "11111111-1111-1111-1111-111111111111"
			row["tls"], row["servername"], row["flow"] = true, host, "xtls-rprx-vision"
			row["client-fingerprint"] = "chrome"
			row["reality-opts"] = map[string]any{"public-key": key, "short-id": "01ab"}
			if i == 17 {
				row["server"] = "192.0.2.1"
			}
			types[name] = C.Vless
		}
		rows = append(rows, row)
		all = append(all, name)
		if i < 19 {
			real = append(real, name)
		}
	}
	data := map[string]any{
		"mode": "rule", "ipv6": false, "proxies": rows,
		"proxy-groups": []map[string]any{
			{"name": "manual", "type": "select", "proxies": append([]string{"auto", "failover"}, all...)},
			{"name": "auto", "type": "url-test", "proxies": all, "interval": 86400},
			{"name": "failover", "type": "fallback", "proxies": all, "interval": 7200},
		},
		"rules": []string{"MATCH,manual"},
	}
	dir := t.TempDir()
	path := filepath.Join(dir, "config.yaml")
	write := func() []byte {
		t.Helper()
		b, err := json.Marshal(data) // JSON is valid YAML.
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, b, 0600); err != nil {
			t.Fatal(err)
		}
		return b
	}
	initial := write()
	unpatched, err := config.UnmarshalRawConfig(initial)
	if err != nil {
		t.Fatal(err)
	}
	patched, err := UnmarshalAndPatch(dir)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(unpatched.Proxy, patched.Proxy) {
		t.Fatal("canonical transport settings changed at staging import")
	}
	for _, group := range patched.ProxyGroup {
		name, _ := group["name"].(string)
		if name == "auto" || name == "failover" {
			members, ok := stringMembers(group["proxies"])
			if !ok || !reflect.DeepEqual(members, real) {
				t.Fatal("automatic group membership changed incorrectly")
			}
		}
	}

	profileLoadLock.Lock()
	cfg, err := parseLocked(patched)
	profileLoadLock.Unlock()
	if err != nil {
		t.Fatal(err)
	}
	defer discardUnappliedConfig(cfg)
	clients := prepareMobileTransports(patched.Proxy, cfg.Proxies)
	if len(clients) != len(rows) {
		t.Fatal("expected mobile handoff support for each static transport")
	}
	health := prepareMobileHealth(patched, cfg)
	if health == nil || len(health.order) != len(real) {
		t.Fatal("parsed static groups did not share the real-node health inventory")
	}
	defer health.stop(true)
	clients.reset() // unused transports must not be reconstructed
	for name, kind := range types {
		if proxy := cfg.Proxies[name]; proxy == nil || proxy.Type() != kind {
			t.Fatal("transport adapter missing or substituted")
		}
		p, ok := cfg.Proxies[name].Adapter().(*mobileTransport)
		if !ok || p.current == nil || p.current.adapter != p.ProxyAdapter {
			t.Fatal("unused transport was replaced")
		}
		if kind == C.Vless {
			if p.reopen != nil {
				t.Fatal("plain VLESS does not need session reconstruction")
			}
			continue
		}
		restored, err := p.reopen()
		if err != nil {
			t.Fatal("could not reconstruct transport")
		}
		if restored.Name() != name || restored.Type() != kind || restored.Addr() != p.Addr() ||
			restored.ProxyInfo() != p.ProxyInfo() || restored.SupportUDP() != p.SupportUDP() {
			t.Fatal("restored transport changed the configured route")
		}
		_ = restored.Close()
	}
	if !reflect.DeepEqual(unpatched.Proxy, patched.Proxy) {
		t.Fatal("reconstruction changed canonical subscription parameters")
	}

	if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
		t.Fatalf("valid static subscription rejected: %v", err)
	}
	if after, err := os.ReadFile(path); err != nil || string(after) != string(initial) {
		t.Fatal("validation rewrote subscription")
	}

	// Constructor validation must fail closed instead of accepting a
	// malformed provider security field or silently dropping it.
	rows[4]["obfs-password"] = ""
	write()
	if err := FetchAndValid(dir, "", false, func(string) {}); !errors.Is(err, errDownloadInvalid) {
		t.Fatal("missing Hy2 obfs password accepted")
	}
	rows[4]["obfs-password"] = "fixture"
	rows[15]["tls"] = false
	write()
	if err := FetchAndValid(dir, "", false, func(string) {}); !errors.Is(err, errDownloadInvalid) {
		t.Fatal("contradictory Reality TLS setting accepted")
	}
}
