package config

import (
	"fmt"
	"reflect"
	"testing"

	"cfa/native/common"

	"github.com/metacubex/mihomo/config"
)

func TestAutomaticGroupsExcludeOnlyExactStaticSubscriptionHints(t *testing.T) {
	const quota = "剩余流量： 100.25 GB"
	const expiry = "套餐到期: 2029-11-03"
	const reset = "距离下次重置剩余: 4 天"
	const real = "Japan - remaining traffic"
	p := func(name string) map[string]any { return map[string]any{"name": name, "type": "anytls"} }
	cfg := &config.RawConfig{
		Proxy: []map[string]any{p(quota), p(expiry), p(reset), p(real), p("US")},
		ProxyGroup: []map[string]any{
			{"type": "url-test", "proxies": []any{quota, real, expiry, "US", reset}},
			{"type": "fallback", "proxies": []string{real, quota, "US"}},
			{"type": "select", "proxies": []string{quota, real}},
			{"type": "fallback", "proxies": []string{quota, "DIRECT"}},
			{"type": "url-test", "use": []string{"dynamic"}, "proxies": []string{quota, real}},
			{"type": "url-test", "include-all": true, "proxies": []string{quota, real}},
			{"type": "url-test", "proxies": []any{quota, 7, real}},
			{"type": "url-test", "proxies": []string{quota}},
			{"type": "fallback", "filter": "剩余", "proxies": []string{quota, real}},
		},
	}
	if err := patchAutomaticHintMembers(cfg, ""); err != nil { t.Fatal(err) }
	if !reflect.DeepEqual(cfg.ProxyGroup[0]["proxies"], []any{real, "US"}) {
		t.Fatal("url-test did not preserve real node order")
	}
	if !reflect.DeepEqual(cfg.ProxyGroup[1]["proxies"], []string{real, "US"}) {
		t.Fatal("fallback did not preserve real node order")
	}
	for i, want := range []any{
		[]string{quota, real}, []string{quota, "DIRECT"}, []string{quota, real},
		[]string{quota, real}, []any{quota, 7, real}, []string{quota}, []string{quota, real},
	} {
		if !reflect.DeepEqual(cfg.ProxyGroup[i+2]["proxies"], want) { t.Fatalf("changed noneligible group %d", i+2) }
	}
	if len(cfg.Proxy) != 5 || cfg.Proxy[0]["name"] != quota { t.Fatal("removed original proxy definition") }
	if err := patchAutomaticHintMembers(cfg, ""); err != nil { t.Fatal(err) }
	if len(cfg.ProxyGroup[0]["proxies"].([]any)) != 2 { t.Fatal("not idempotent") }
}

func TestSubscriptionHintPatternDoesNotMatchOrdinaryNodes(t *testing.T) {
	for _, name := range []string{"剩余流量优化-日本", "套餐到期优化", "US remaining traffic fast", "日本-100 GB"} {
		if common.IsSubscriptionHint(name) { t.Fatalf("ordinary label matched: %q", name) }
	}
}

// Synthetic shape of the reviewed subscription: no provider addresses,
// credentials, keys or subscriber metadata. Keep protocol options and every
// real route while omitting three information labels from automatic groups.
func TestSubscriptionCompatibilityMatrixRetainsRealAutomaticRoutes(t *testing.T) {
	hints := []string{"剩余流量: 1 GB", "距离下次重置剩余: 2 天", "套餐到期: 2030-01-01"}
	proxies := make([]map[string]any, 0, 21)
	all := make([]string, 0, 21)
	for _, name := range hints {
		proxies = append(proxies, map[string]any{"name": name, "type": "anytls", "skip-cert-verify": true})
		all = append(all, name)
	}
	real := make([]string, 0, 18)
	for i := 0; i < 18; i++ {
		name := fmt.Sprintf("fixture-%d", i)
		row := map[string]any{"name": name, "udp": true}
		switch {
		case i < 4:
			row["type"] = "anytls"
			row["skip-cert-verify"] = true
		case i < 15:
			row["type"] = "hysteria2"
			row["skip-cert-verify"] = true
			if i < 13 { row["obfs"] = "salamander"; row["obfs-password"] = "fixture" }
		default:
			row["type"] = "vless"
			row["tls"] = true
			row["flow"] = "xtls-rprx-vision"
			row["client-fingerprint"] = "chrome"
			row["reality-opts"] = map[string]any{"public-key": "fixture"}
		}
		proxies = append(proxies, row)
		real = append(real, name)
		all = append(all, name)
	}
	manual := append([]string{"auto", "failover"}, all...)
	cfg := &config.RawConfig{
		Proxy: proxies,
		ProxyGroup: []map[string]any{
			{"name":"manual", "type":"select", "proxies":manual},
			{"name":"auto", "type":"url-test", "proxies":all, "interval":86400},
			{"name":"failover", "type":"fallback", "proxies":all, "interval":7200},
		},
	}
	if err := patchProxies(cfg, ""); err != nil { t.Fatal(err) }
	if err := patchAutomaticHintMembers(cfg, ""); err != nil { t.Fatal(err) }
	if len(cfg.Proxy) != 21 || !reflect.DeepEqual(cfg.ProxyGroup[0]["proxies"], manual) {
		t.Fatal("manual group or definitions changed")
	}
	for i, interval := range []int{86400,7200} {
		if !reflect.DeepEqual(cfg.ProxyGroup[i+1]["proxies"], real) || cfg.ProxyGroup[i+1]["interval"] != interval {
			t.Fatal("automatic group did not preserve real routes and provider interval")
		}
	}
	for _, row := range cfg.Proxy {
		if row["type"] == "anytls" || row["type"] == "hysteria2" {
			if row["skip-cert-verify"] != true { t.Fatal("explicit provider TLS option changed") }
		}
	}
}
