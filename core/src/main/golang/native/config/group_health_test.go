package config

import (
	"context"
	"maps"
	"reflect"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"github.com/metacubex/mihomo/common/utils"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
)

type recordedHealthProxy struct {
	C.Proxy
	url    string
	status utils.IntRanges[uint16]
}

func (p *recordedHealthProxy) URLTest(_ context.Context, url string, status utils.IntRanges[uint16]) (uint16, error) {
	p.url, p.status = url, status
	return 1, nil
}

func TestStandardGroupCheckRequiresHTTPSAnd204(t *testing.T) {
	const legacy = "http://www.gstatic.com/generate_204"
	for _, kind := range []string{"select", "url-test", "fallback"} {
		group := map[string]any{"name": "group", "type": kind, "proxies": []string{"node"}}
		if kind != "select" {
			group["url"], group["interval"] = legacy, 86400
		}
		raw := &config.RawConfig{
			ProxyGroup: []map[string]any{group},
			Proxy:      []map[string]any{{"name": "node", "type": "anytls", "server": "fixture.invalid", "port": 443}},
		}
		if err := process(raw, t.TempDir()); err != nil {
			t.Fatal(err)
		}
		if kind != "select" && group["interval"] != 86400 {
			t.Fatal("changed provider interval")
		}
		node := &recordedHealthProxy{Proxy: adapter.NewProxy(outbound.NewBase(outbound.BaseOption{Name: "node"}))}
		proxies := map[string]C.Proxy{"node": node, "COMPATIBLE": node}
		parsed, err := outboundgroup.ParseProxyGroup(group, proxies, make(map[string]P.ProxyProvider), nil, nil)
		if err != nil {
			t.Fatal(err)
		}
		parsed.Providers()[0].HealthCheck()
		if node.url != "https://www.gstatic.com/generate_204" || !node.status.Check(204) ||
			node.status.Check(200) || node.status.Check(302) || node.status.Check(503) {
			t.Fatalf("%s accepted an unexpected health response", kind)
		}
	}
}

func TestPreserveCustomGroupChecks(t *testing.T) {
	const legacy = "http://www.gstatic.com/generate_204"
	for _, group := range []map[string]any{
		{"type": "fallback", "url": legacy, "expected-status": "*"},
		{"type": "url-test", "url": legacy, "expected-status": "200/204"},
		{"type": "url-test", "url": legacy, "Expected-Status": "*"},
		{"type": "select", "URL": "https://example.org/check"},
		{"type": "url-test", "url": legacy + "?region=custom"},
		{"type": "url-test", "url": "http://example.org/generate_204"},
		{"type": "select", "use": []string{"provider"}},
		{"type": "fallback", "include-all": true, "url": legacy},
		{"type": "url-test", "url": 42},
	} {
		group["proxies"] = []string{"node"}
		before := maps.Clone(group)
		raw := &config.RawConfig{ProxyGroup: []map[string]any{group}}
		if err := patchGroupHealth(raw, ""); err != nil || !reflect.DeepEqual(before, group) {
			t.Fatal("modified a custom or provider-managed check")
		}
	}
}
