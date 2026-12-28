package tunnel

import (
	"context"
	"sync/atomic"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	impl "github.com/metacubex/mihomo/adapter/provider"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
)

// Use the real provider/adapter parse path, without starting a fetcher, opening
// a socket or using any real credentials. Overrides and membership are those
// of the live runtime objects, not guesses from their label.
func fixturePD(t *testing.T, name, dialer string) P.ProxyProvider {
	t.Helper()
	pd, err := impl.ParseProxyProvider(name, map[string]any{
		"type": "inline", "dialer-proxy": dialer, "payload": []map[string]any{
			{"type": "anytls", "name": "duplicate label", "password": "test", "server": "127.0.0.1", "port": 443},
			{"type": "vless", "name": "private transport", "uuid": "11111111-1111-4111-8111-111111111111", "server": "127.0.0.1", "port": 444},
		},
	}, nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if c, ok := pd.(interface{ Close() error }); ok {
			_ = c.Close()
		}
	})
	return pd
}

func TestLiveProviderEligibilityCoverageAndExactRetest(t *testing.T) {
	pd := fixturePD(t, "feed", "")
	old := fixturePD(t, "feed", "") // same name/address, entirely different adapter
	chain := fixturePD(t, "chain", "previous-hop")
	b := &nodeBatch{providers: map[string]P.ProxyProvider{"feed": pd, "chain": chain}, samples: map[C.Proxy]nodeReading{}}
	sc := b.scope([]P.ProxyProvider{pd, old, chain})
	live := pd.Proxies()[0]
	other := old.Proxies()[0]
	for _, p := range []C.Proxy{other, pd.Proxies()[1], chain.Proxies()[0]} {
		if _, _, state, _ := b.state(p, time.Now(), sc); state != "unsupported" {
			t.Fatal("unverified candidate accepted", state)
		}
	}
	if _, _, state, _ := b.state(live, time.Now(), sc); state != "pending" {
		t.Fatal(state)
	}
	id := nodeID(live)
	if len(id) != 36 || id == nodeID(other) {
		t.Fatal("unstable instance id")
	}
	calls := 0
	probe := func(_ context.Context, p C.Proxy, target nodeTarget) int {
		calls++
		if p != live || target.kind != "tcp" || target.provider != pd {
			t.Error("incorrect endpoint")
		}
		return 24
	}
	members := append([]C.Proxy{other}, pd.Proxies()...)
	if err := b.measureMembers(members, sc, nodeID(other), probe); err != errNodeUnavailable {
		t.Fatal(err)
	}
	if err := b.measureMembers(members, sc, id, probe); err != nil {
		t.Fatal(err)
	}
	if err := b.measureMembers(members, sc, id, probe); err != errNodeRecent {
		t.Fatal(err)
	}
	if calls != 1 {
		t.Fatal("expected single exact probe, got", calls)
	}
	if ms, kind, state, remaining := b.state(live, time.Now(), sc); ms != 24 || kind != "tcp" || state != "measured" || remaining <= 0 {
		t.Fatal(ms, kind, state, remaining)
	}
	if ms, _, state, _ := b.state(live, time.Now().Add(displayDelayMaxAge), sc); ms != unknownDisplayDelay || state != "pending" {
		t.Fatal(ms, state)
	}
	b.mu.Lock()
	b.invalidate()
	b.mu.Unlock()
	if err := b.measureMembers(members, sc, id, probe); err != errNodeUnavailable {
		t.Fatal("stale network scope reused", err)
	}
}
func TestFailedSampleHasNoNumericRTTAndCanExpire(t *testing.T) {
	p := sampleProxy("127.0.0.1:1", C.Vless)
	b := &nodeBatch{eligible: map[C.Proxy]nodeTarget{p: {kind: "tcp"}}, samples: map[C.Proxy]nodeReading{}}
	sc := b.scope(nil)
	err := b.measureMembers([]C.Proxy{p}, sc, "", func(context.Context, C.Proxy, nodeTarget) int { return unknownDisplayDelay })
	if err != nil {
		t.Fatal(err)
	}
	if ms, kind, s, r := b.state(p, time.Now(), sc); ms != unknownDisplayDelay || kind != "" || s != "failed" || r <= 0 {
		t.Fatal(ms, kind, s, r)
	}
}

type revisionFixture struct {
	P.ProxyProvider
	revision atomic.Uint32
}

func (p *revisionFixture) Version() uint32 { return p.revision.Load() }

func TestProviderRefreshDuringProbeRejectsOldReceipt(t *testing.T) {
	pd := &revisionFixture{ProxyProvider: fixturePD(t, "feed", "")}
	p := pd.Proxies()[0]
	b := &nodeBatch{samples: map[C.Proxy]nodeReading{}}
	for _, id := range []string{nodeID(p), ""} {
		sc := nodeScope{targets: map[C.Proxy]nodeTarget{p: {kind: "tcp", provider: pd, version: pd.Version()}}}
		if err := b.measureMembers([]C.Proxy{p}, sc, id, func(context.Context, C.Proxy, nodeTarget) int {
			pd.revision.Add(1)
			return 37
		}); err != errNodeUnavailable {
			t.Fatal("receipt survived replaced provider", err)
		}
		if len(b.samples) != 0 {
			t.Fatal("published obsolete success")
		}
	}
}

func TestManualSelectionRejectsStaleRowWithoutDisconnecting(t *testing.T) {
	pd := fixturePD(t, "fixture", "")
	selector, err := outboundgroup.NewSelector(outboundgroup.GroupCommonOption{Name: "manual"},
		outboundgroup.SelectorOption{}, pd.Proxies()[0], []P.ProxyProvider{pd})
	if err != nil {
		t.Fatal(err)
	}
	previous := selector.Now()
	disconnected := 0
	prepareClose := func(string) func() { return func() { disconnected++ } }
	if applyManualSelection("manual", "removed node", selector.Set, prepareClose, func() bool { return selector.Now() != previous }) || disconnected != 0 || selector.Now() != previous {
		t.Fatal("rejected choice changed route or closed connections")
	}
	next := pd.Proxies()[1].Name()
	if !applyManualSelection("manual", next, selector.Set, prepareClose, func() bool { return selector.Now() != previous }) || disconnected != 1 || selector.Now() != next {
		t.Fatal("valid manual choice did not apply once")
	}
	if !applyManualSelection("manual", next, selector.Set, prepareClose, func() bool { return selector.Now() != next }) || disconnected != 1 {
		t.Fatal("unchanged choice disconnected traffic")
	}
}

func TestInlinePayloadProvenanceAndTransports(t *testing.T) {
	rows := []map[string]any{
		{"type": "vless", "name": "direct TCP", "network": "ws", "uuid": "11111111-1111-4111-8111-111111111111", "server": "127.0.0.1", "port": 443},
		{"type": "hysteria2", "name": "direct QUIC", "password": "fixture", "server": "127.0.0.1", "sni": "localhost", "port": 17000},
		{"type": "hysteria2", "name": "obfuscated", "password": "fixture", "server": "127.0.0.1", "obfs": "salamander", "obfs-password": "fixture", "port": 17001},
	}
	src := map[string]any{"type": "inline", "payload": rows}
	raw, err := impl.ParseProxyProvider("local", src, nil)
	if err != nil {
		t.Fatal(err)
	}
	pd := raw.(*impl.InlineProvider)
	defer pd.Close()
	out := map[C.Proxy]nodeTarget{}
	recordInlineTargets(out, src, pd)
	ps := pd.Proxies()
	if out[ps[0]].kind != "tcp" || out[ps[1]].kind != "quic" || out[ps[2]].kind != "" {
		t.Fatal("unexpected inline transports")
	}
	for _, bad := range []map[string]any{
		{"type": "inline", "payload": rows, "override": map[string]any{}},
		{"type": "inline", "payload": []any{rows[1], rows[0], rows[2]}},
		{"type": "http", "payload": rows},
	} {
		out = map[C.Proxy]nodeTarget{}
		recordInlineTargets(out, bad, pd)
		if len(out) > 0 {
			t.Fatal("accepted ambiguous provider")
		}
	}
}

func TestGroupRetestReportsNoWorkAndInvalidation(t *testing.T) {
	p := sampleProxy("127.0.0.1:1", C.AnyTLS)
	b := &nodeBatch{samples: map[C.Proxy]nodeReading{}}
	members := []C.Proxy{p}
	never := func(context.Context, C.Proxy, nodeTarget) int {
		t.Fatal("unexpected probe")
		return 0
	}
	if err := b.measureMembers(members, b.scope(nil), "", never); err != errNodeUnavailable {
		t.Fatal("unsupported batch reported success:", err)
	}
	b.eligible = map[C.Proxy]nodeTarget{p: {kind: "tcp"}}
	if err := b.measureMembers(members, b.scope(nil), "", func(context.Context, C.Proxy, nodeTarget) int { return 12 }); err != nil {
		t.Fatal(err)
	}
	if err := b.measureMembers(members, b.scope(nil), "", never); err != errNodeRecent {
		t.Fatal("throttled batch reported success:", err)
	}
	b.mu.Lock()
	b.invalidate()
	b.mu.Unlock()
	if err := b.measureMembers(members, b.scope(nil), "", func(context.Context, C.Proxy, nodeTarget) int {
		b.mu.Lock()
		b.invalidate()
		b.mu.Unlock()
		return 13
	}); err != errNodeUnavailable || len(b.samples) != 0 {
		t.Fatal("invalidated batch reported success:", err)
	}
}

func TestParsedProviderTrojanAndAnyTLSGuardState(t *testing.T) {
	pd, err := impl.ParseProxyProvider("fixture", map[string]any{
		"type": "inline", "payload": []map[string]any{
			{"type": "anytls", "name": "a", "server": "127.0.0.1", "port": 443, "password": "fixture"},
			{"type": "trojan", "name": "b", "server": "127.0.0.1", "port": 444, "password": "fixture"},
			{"type": "trojan", "name": "c", "server": "127.0.0.1", "port": 445, "password": "fixture", "dialer-proxy": "another-hop"},
		},
	}, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer pd.(*impl.InlineProvider).Close()
	b := &nodeBatch{providers: map[string]P.ProxyProvider{"fixture": pd}, samples: map[C.Proxy]nodeReading{}}
	sc := b.scope([]P.ProxyProvider{pd})
	ps := pd.Proxies()
	for _, p := range ps[:2] {
		if _, _, state, _ := b.stateWithProtection(p, time.Now(), sc, false); state != "unavailable" {
			t.Fatalf("unready transport %s: %s", p.Name(), state)
		}
		if _, _, state, _ := b.stateWithProtection(p, time.Now(), sc, true); state != "pending" {
			t.Fatalf("ready transport %s: %s", p.Name(), state)
		}
	}
	if _, _, state, _ := b.stateWithProtection(ps[2], time.Now(), sc, true); state != "unsupported" {
		t.Fatal("chained Trojan accepted:", state)
	}
}

func TestSelectedLeafScopeBuildsOnlyExactRequestedProviderTarget(t *testing.T) {
	pd, err := impl.ParseProxyProvider("large", map[string]any{
		"type": "inline", "payload": []map[string]any{
			{"type": "anytls", "name": "selected", "server": "127.0.0.1", "port": 443, "password": "fixture"},
			{"type": "trojan", "name": "unselected", "server": "127.0.0.1", "port": 444, "password": "fixture"},
			{"type": "anytls", "name": "another", "server": "127.0.0.1", "port": 445, "password": "fixture"},
		},
	}, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer pd.(*impl.InlineProvider).Close()
	other := fixturePD(t, "unrelated", "")
	// Recreate an identically named provider and node. Exact membership, not
	// address, label or declared provider name, must authorize eligibility.
	stale, err := impl.ParseProxyProvider("large", map[string]any{
		"type": "inline", "payload": []map[string]any{
			{"type": "anytls", "name": "selected", "server": "127.0.0.1", "port": 443, "password": "fixture"},
		},
	}, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer stale.(*impl.InlineProvider).Close()
	b := &nodeBatch{providers: map[string]P.ProxyProvider{"large": pd, "unrelated": other}, samples: map[C.Proxy]nodeReading{}}
	providers := []P.ProxyProvider{stale, other, pd}
	ps := pd.Proxies()
	selected := b.scopeForMember(providers, ps[0])
	if len(selected.targets) != 1 {
		t.Fatalf("single-leaf view built %d targets", len(selected.targets))
	}
	all := b.scope(providers)
	if len(all.targets) != len(ps)+1 {
		t.Fatalf("full group view lost coverage: %d", len(all.targets))
	}
	if selected.targets[ps[0]] != all.targets[ps[0]] {
		t.Fatal("single-leaf eligibility differs from group eligibility")
	}
	if _, _, state, _ := b.stateWithProtection(ps[0], time.Now(), selected, true); state != "pending" {
		t.Fatal("selected node lost eligibility")
	}
	for _, p := range []C.Proxy{ps[1], ps[2], stale.Proxies()[0], other.Proxies()[0]} {
		if _, _, state, _ := b.stateWithProtection(p, time.Now(), selected, true); state != "unsupported" {
			t.Fatalf("unrequested or stale candidate accepted: %s", state)
		}
	}
	if staleOnly := b.scopeForMember(providers, stale.Proxies()[0]); len(staleOnly.targets) != 0 {
		t.Fatal("stale same-name provider authorized its old node")
	}
	if excluded := b.scopeForMember([]P.ProxyProvider{other, stale}, ps[0]); len(excluded.targets) != 0 {
		t.Fatal("provider outside the group authorized a target")
	}
	if empty := b.scopeForMember(providers, nil); len(empty.targets) != 0 {
		t.Fatal("empty request should build no targets")
	}
	b.mu.Lock()
	b.invalidate()
	b.mu.Unlock()
	if _, _, state, _ := b.stateWithProtection(ps[0], time.Now(), selected, true); state != "unavailable" {
		t.Fatal("previous generation survived", state)
	}
}

func TestParsedStaticProfileDirectTransportGuardState(t *testing.T) {
	rows := []map[string]any{
		{"type": "anytls", "name": "anytls", "server": "127.0.0.1", "port": 443, "password": "fixture"},
		{"type": "trojan", "name": "trojan", "server": "127.0.0.1", "port": 444, "password": "fixture"},
		{"type": "vless", "name": "vless", "server": "127.0.0.1", "port": 445, "uuid": "11111111-1111-4111-8111-111111111111", "network": "tcp"},
		{"type": "hysteria2", "name": "hysteria2", "server": "127.0.0.1", "port": 446, "password": "fixture", "sni": "localhost"},
	}
	parsed := make(map[string]C.Proxy)
	for _, row := range rows {
		p, err := adapter.ParseProxy(row)
		if err != nil {
			t.Fatal(err)
		}
		parsed[p.Name()] = p
		t.Cleanup(func() { _ = p.Close() })
	}
	ConfigureNodeMeasurements(rows, parsed, nil, nil)
	defer ConfigureNodeMeasurements(nil, nil, nil, nil)
	sc := nodes.scope(nil)
	for _, p := range parsed {
		if _, _, state, _ := nodes.stateWithProtection(p, time.Now(), sc, false); state != "unavailable" {
			t.Fatalf("%s unready: %s", p.Name(), state)
		}
		if _, _, state, _ := nodes.stateWithProtection(p, time.Now(), sc, true); state != "pending" {
			t.Fatalf("%s ready: %s", p.Name(), state)
		}
	}
	InvalidateNodeDelays()
	for _, p := range parsed {
		if _, _, state, _ := nodes.stateWithProtection(p, time.Now(), sc, true); state != "unavailable" {
			t.Fatalf("%s stale generation: %s", p.Name(), state)
		}
	}
}
