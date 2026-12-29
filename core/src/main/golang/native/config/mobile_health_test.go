package config

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"cfa/native/logging"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"github.com/metacubex/mihomo/adapter/provider"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
)

type healthSink struct {
	*outbound.Base
	dial func(context.Context, C.AdapterType)
}

func (s *healthSink) DialContext(ctx context.Context, _ *C.Metadata) (C.Conn, error) {
	s.dial(ctx, s.Type())
	return nil, errors.New("offline fixture")
}

// Exercise the real static provider, URLTest and history publication code,
// substituting only the final dial. No sockets or production credentials.
func offlineMobileGroups(t *testing.T, dial func(context.Context, C.AdapterType), change func(*config.RawConfig)) (*mobileHealth, *config.Config) {
	t.Helper()
	raw := &config.RawConfig{}
	cfg := &config.Config{
		Proxies: map[string]C.Proxy{
			"COMPATIBLE": adapter.NewProxy(outbound.NewBase(outbound.BaseOption{Name: "COMPATIBLE", Type: C.Compatible})),
		},
		Providers: map[string]P.ProxyProvider{},
	}
	t.Cleanup(func() { discardUnappliedConfig(cfg) })
	names := []string{"剩余流量：1 GB", "距离下次重置剩余：1 天", "套餐到期：2030-01-01"}
	for i := 0; i < 19; i++ {
		names = append(names, fmt.Sprintf("node-%d", i))
	}
	for i, name := range names {
		kind, typ := C.AnyTLS, "anytls"
		if i >= 7 {
			kind, typ = C.Hysteria2, "hysteria2"
		}
		if i >= 18 {
			kind, typ = C.Vless, "vless"
		}
		row := map[string]any{"name": name, "type": typ, "server": "test.invalid", "port": 443, "udp": true}
		if i > 3 {
			row["port"] = 443 + i
		}
		raw.Proxy = append(raw.Proxy, row)
		sink := &healthSink{Base: outbound.NewBase(outbound.BaseOption{Name: name, Type: kind}), dial: dial}
		cfg.Proxies[name] = adapter.NewProxy(&mobileTransport{ProxyAdapter: sink, current: &pathClient{adapter: sink}, diagnosticKind: kind})
	}
	const url = "http://www.gstatic.com/generate_204"
	raw.ProxyGroup = []map[string]any{
		{"name": "auto", "type": "url-test", "interval": 86400, "url": url, "proxies": slices.Clone(names)},
		{"name": "backup", "type": "fallback", "interval": 7200, "url": url, "proxies": slices.Clone(names)},
		{"name": "manual", "type": "select", "proxies": append([]string{"auto", "backup"}, names...)},
	}
	if change != nil {
		change(raw)
	}
	if err := process(raw, t.TempDir()); err != nil {
		t.Fatal(err)
	}
	for _, row := range raw.ProxyGroup {
		group, err := outboundgroup.ParseProxyGroup(row, cfg.Proxies, cfg.Providers, nil, nil)
		if err != nil {
			t.Fatal(err)
		}
		cfg.Proxies[group.Name()] = adapter.NewProxy(group)
	}
	h := prepareMobileHealth(raw, cfg)
	t.Cleanup(func() { h.stop(true) })
	return h, cfg
}

func TestMobileHealthMixedSubscription(t *testing.T) {
	logging.ClearNetworkDiagnostics()
	t.Cleanup(logging.ClearNetworkDiagnostics)
	started := make(chan C.AdapterType, 100)
	release := make(chan struct{})
	var active, peak atomic.Int32
	var attempts [3]atomic.Int32
	h, cfg := offlineMobileGroups(t, func(ctx context.Context, kind C.AdapterType) {
		if deadline, ok := ctx.Deadline(); !ok || time.Until(deadline) > 5*time.Second {
			t.Error("unexpected timeout")
		}
		switch kind {
		case C.AnyTLS:
			attempts[0].Add(1)
		case C.Hysteria2:
			attempts[1].Add(1)
		case C.Vless:
			attempts[2].Add(1)
		default:
			t.Error("unexpected transport")
		}
		n := active.Add(1)
		defer active.Add(-1)
		for old := peak.Load(); n > old; old = peak.Load() {
			if peak.CompareAndSwap(old, n) {
				break
			}
		}
		started <- kind
		select {
		case <-release:
		case <-ctx.Done():
		}
	}, nil)
	if h == nil || len(h.order) != 19 || len(h.automatic) != 1 {
		t.Fatal("missing full-profile check")
	}
	var wg sync.WaitGroup
	for _, name := range []string{"manual", "auto", "backup"} {
		slots, shared := cfg.Providers[name].(*provider.CompatibleProvider).MobileProbeSlots()
		if !shared || slots == nil || slots != h.slots() {
			t.Fatalf("%s did not share the current path's budget", name)
		}
		wg.Add(1)
		go func(pd P.ProxyProvider) { defer wg.Done(); pd.HealthCheck() }(cfg.Providers[name])
	}
	first := map[C.AdapterType]int{}
	for i := 0; i < 6; i++ {
		select {
		case kind := <-started:
			first[kind]++
		case <-time.After(2 * time.Second):
			close(release)
			wg.Wait()
			t.Fatal("did not fill six slots")
		}
	}
	close(release)
	wg.Wait()
	if peak.Load() != 6 || len(started)+6 != 19 || first[C.AnyTLS] != 2 || first[C.Hysteria2] != 2 || first[C.Vless] != 2 {
		t.Fatalf("peak=%d total=%d first=%v", peak.Load(), len(started)+6, first)
	}
	// Actual 20:34 export showed these 19 routes and 57 terminal
	// checks. Coalescing should preserve precisely one per transport node.
	if got := [3]int32{attempts[0].Load(), attempts[1].Load(), attempts[2].Load()}; got != [3]int32{4, 11, 4} {
		t.Fatalf("expected one attempt per node, by protocol; got %v", got)
	}
	assertMobileHealthReceipts(t, 19)
	for _, node := range h.order {
		history := node.ExtraDelayHistories()[C.DefaultTestURL].History
		if len(history) != 1 || node.AliveForTestUrl(C.DefaultTestURL) {
			t.Fatal("missing or duplicated failure history")
		}
	}
	manual := cfg.Providers["manual"].Proxies()
	if len(manual) != 24 || manual[0] != cfg.Proxies["auto"] || manual[1] != cfg.Proxies["backup"] || manual[5] != cfg.Proxies["node-0"] {
		t.Fatal("changed manual membership or order")
	}
}

// Assert the single shared batch has a distinct opaque node identifier for
// every terminal receipt, without relying on authored node identifiers.
func assertMobileHealthReceipts(t *testing.T, want int) {
	t.Helper()
	rows, dropped := logging.DrainNetworkDiagnostics(128)
	if dropped != 0 {
		t.Fatalf("fixture lost diagnostics: %d", dropped)
	}
	const zeroID = "0000000000000000"
	seen := make(map[string]bool)
	batch := ""
	for _, row := range rows {
		if !strings.Contains(row.Message, " kind=health ") || !strings.Contains(row.Message, " phase=website_") {
			continue
		}
		fields := strings.Fields(row.Message)
		if len(fields) < 2 {
			t.Fatal("missing identifier fields")
		}
		node, nodeOK := strings.CutPrefix(fields[len(fields)-2], "node=")
		id, batchOK := strings.CutPrefix(fields[len(fields)-1], "batch=")
		if !nodeOK || !batchOK || len(node) != 16 || len(id) != 16 || node == zeroID || id == zeroID {
			t.Fatal("missing current-path node or batch identity")
		}
		if seen[node] || (batch != "" && id != batch) {
			t.Fatal("duplicate node or multiple batches in shared workload")
		}
		seen[node] = true
		batch = id
	}
	if len(seen) != want {
		t.Fatalf("expected %d current-path terminal receipts, got %d", want, len(seen))
	}
}

func TestMobileHealthHandoffDiscardsOldResults(t *testing.T) {
	logging.ClearNetworkDiagnostics()
	t.Cleanup(logging.ClearNetworkDiagnostics)
	var attempts atomic.Int32
	started := make(chan struct{}, 6)
	release := make(chan struct{})
	h, cfg := offlineMobileGroups(t, func(ctx context.Context, _ C.AdapterType) {
		if attempts.Add(1) <= 6 {
			started <- struct{}{}
			<-release // deliberately return after the new path has published
			if ctx.Err() == nil {
				t.Error("old dial not canceled")
			}
		}
	}, nil)
	if h == nil {
		t.Fatal("missing health guard")
	}
	done := make(chan struct{})
	go func() { defer close(done); cfg.Providers["auto"].HealthCheck() }()
	for i := 0; i < 6; i++ {
		select {
		case <-started:
		case <-time.After(2 * time.Second):
			close(release)
			<-done
			t.Fatal("batch not started")
		}
	}
	previous := installedTransports.Swap(&mobileProfile{health: h})
	defer installedTransports.Store(previous)
	reset := PrepareTransportReset()
	reset()
	cfg.Providers["backup"].HealthCheck()
	close(release)
	<-done
	if attempts.Load() != 25 {
		t.Fatalf("stale queue or new batch suppressed: %d", attempts.Load())
	}
	for _, p := range h.order {
		if len(p.DelayHistory()) != 1 || len(p.ExtraDelayHistories()[C.DefaultTestURL].History) != 1 {
			t.Fatal("stale history published")
		}
	}
	// A retired scope intentionally returns after the new network's results.
	// Those six late errors must not be counted as failed node receipts on
	// the current path (nor as terminal receipts for the retired batch).
	assertMobileHealthReceipts(t, 19)
	lateReset := PrepareTransportReset()
	installMobileProfile(nil)
	lateReset()
	cfg.Providers["manual"].HealthCheck()
	if attempts.Load() != 25 {
		t.Fatal("retired profile resumed")
	}
}

func TestMobileHealthKeepsIndependentChecks(t *testing.T) {
	for _, kind := range []string{"url", "status", "timeout", "order", "distinct hint", "filter"} {
		t.Run(kind, func(t *testing.T) {
			var n atomic.Int32
			_, cfg := offlineMobileGroups(t, func(context.Context, C.AdapterType) { n.Add(1) }, func(raw *config.RawConfig) {
				row := raw.ProxyGroup[1]
				switch kind {
				case "url":
					row["url"] = "https://other.invalid"
				case "status":
					row["expected-status"] = "200"
				case "timeout":
					row["timeout"] = 2000
				case "order":
					slices.Reverse(row["proxies"].([]string))
				case "distinct hint":
					raw.Proxy[0]["port"] = 80
				case "filter":
					row["filter"] = "node"
				}
			})
			cfg.Providers["auto"].HealthCheck()
			target := "backup"
			if kind == "distinct hint" {
				target = "manual"
			}
			if _, shared := cfg.Providers[target].(*provider.CompatibleProvider).MobileProbeSlots(); shared {
				t.Fatal("independent checks must retain sequential testing")
			}
			cfg.Providers[target].HealthCheck()
			if n.Load() <= 19 {
				t.Fatal("different check was coalesced")
			}
		})
	}
}
