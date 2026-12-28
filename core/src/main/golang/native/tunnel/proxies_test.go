package tunnel

import (
	"sort"
	"strconv"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	P "github.com/metacubex/mihomo/adapter/provider"
	C "github.com/metacubex/mihomo/constant"
	CP "github.com/metacubex/mihomo/constant/provider"
)

func TestDisplayDelayMatchesCurrentGroup(t *testing.T) {
	now := time.Unix(2000, 0)
	sample := func(age time.Duration, delay uint16) C.DelayHistory {
		return C.DelayHistory{Time: now.Add(-age), Delay: delay}
	}
	history := map[string]C.ProxyState{
		"node":   {Alive: true, History: []C.DelayHistory{sample(0, 43)}},
		"panel":  {Alive: true, History: []C.DelayHistory{sample(0, 230)}},
		"failed": {Alive: false, History: []C.DelayHistory{sample(time.Minute, 75), sample(0, 0)}},
		"zero":   {Alive: true, History: []C.DelayHistory{sample(0, 0)}},
		"stale":  {Alive: true, History: []C.DelayHistory{sample(displayDelayMaxAge+time.Second, 50)}},
		"future": {Alive: true, History: []C.DelayHistory{sample(-time.Second, 1)}},
		"slow":   {Alive: true, History: []C.DelayHistory{sample(time.Minute, 40000)}},
		"":       {Alive: true, History: []C.DelayHistory{sample(0, 12)}},
	}
	for url, want := range map[string]int{
		"node": 43, "panel": 230, "slow": 40000,
		"missing": unknownDisplayDelay, "failed": unknownDisplayDelay, "zero": unknownDisplayDelay,
		"stale": unknownDisplayDelay, "future": unknownDisplayDelay, "": unknownDisplayDelay,
	} {
		if got := displayDelay(history, url, now); got != want {
			t.Errorf("displayDelay(%q) = %d, want %d", url, got, want)
		}
	}
}

type delayTestProvider struct{ CP.ProxyProvider }

func (delayTestProvider) Name() string { return P.ReservedName }

type delayTestGroup struct {
	outboundgroup.ProxyGroup
	kind C.AdapterType
	name string
	meta string
	pds  []CP.ProxyProvider
}

func (g delayTestGroup) Type() C.AdapterType           { return g.kind }
func (g delayTestGroup) Name() string                  { return g.name }
func (g delayTestGroup) Providers() []CP.ProxyProvider { return g.pds }
func (g delayTestGroup) MarshalJSON() ([]byte, error)  { return []byte(g.meta), nil }

func TestGroupDelayURL(t *testing.T) {
	for _, tt := range []struct {
		group delayTestGroup
		want  string
	}{
		{delayTestGroup{kind: C.URLTest, meta: `{"testUrl":"https://target.test/204"}`}, "https://target.test/204"},
		{delayTestGroup{kind: C.Selector, name: "select", meta: `{"testUrl":""}`}, C.DefaultTestURL},
		{delayTestGroup{kind: C.Selector, name: "GLOBAL", meta: `{"testUrl":""}`, pds: []CP.ProxyProvider{delayTestProvider{}}}, ""},
		{delayTestGroup{kind: C.Fallback, meta: `{}`}, ""},
		{delayTestGroup{kind: C.Selector, meta: `garbled`}, ""},
	} {
		if got := groupDelayURL(tt.group); got != tt.want {
			t.Errorf("groupDelayURL(%s) = %q, want %q", tt.group.meta, got, tt.want)
		}
	}
}


func TestExactSelectedLeafDoesNotGuess(t *testing.T) {
	a := sampleProxy("127.0.0.1:443", C.AnyTLS)
	b := sampleProxy("127.0.0.1:444", C.Vless)
	if exactSelectedLeaf([]C.Proxy{a}, "test") != a ||
		exactSelectedLeaf([]C.Proxy{a, b}, "test") != nil ||
		exactSelectedLeaf([]C.Proxy{a}, "missing") != nil ||
		exactSelectedLeaf([]C.Proxy{sampleProxy("127.0.0.1:443", C.Direct)}, "test") != nil {
		t.Fatal("selected leaf must match exactly one nonlocal node")
	}
}

type readbackGroup struct {
	outboundgroup.ProxyGroup
	name    string
	kind    C.AdapterType
	now     string
	members []C.Proxy
	cached C.Proxy
	onUnwrap func()
}

func (g *readbackGroup) Type() C.AdapterType { return g.kind }
func (g *readbackGroup) Name() string       { return g.name }
func (g *readbackGroup) Now() string        { return g.now }
func (g *readbackGroup) Proxies() []C.Proxy { return g.members }
func (g *readbackGroup) Unwrap(_ *C.Metadata, _ bool) C.Proxy {
	if g.onUnwrap != nil {
		g.onUnwrap()
	}
	if g.cached != nil {
		return g.cached
	}
	return exactHomeMember(g.members, g.now)
}

type readbackGroupProxy struct {
	C.Proxy
	group *readbackGroup
}

func (p *readbackGroupProxy) Name() string            { return p.group.name }
func (p *readbackGroupProxy) Adapter() C.ProxyAdapter { return p.group }

func TestLinkedGroupReadbackIsExactAndAligned(t *testing.T) {
	a := sampleProxy("127.0.0.1:443", C.AnyTLS)
	b := sampleProxy("127.0.0.1:444", C.Trojan)
	linked := &readbackGroupProxy{group: &readbackGroup{name: "linked", kind: C.Selector, now: a.Name(), members: []C.Proxy{a}}}
	absent := &readbackGroupProxy{group: &readbackGroup{name: "absent", kind: C.Selector, now: a.Name(), members: []C.Proxy{a}}}
	root := &readbackGroupProxy{group: &readbackGroup{name: "parent", members: []C.Proxy{linked, a}}}
	proxies := map[string]C.Proxy{"parent": root, "linked": linked, "absent": absent, a.Name(): a}
	read := func() map[string]C.Proxy { return proxies }
	names := []string{"absent", "linked", a.Name(), "missing"}
	got := queryProxyGroupSelections(read, "parent", names)
	if len(got) != len(names) || got[0] != "" || got[1] != a.Name() || got[2] != "" || got[3] != "" {
		t.Fatalf("wrong exact readback: %v", got)
	}
	linked.group.now = "no-longer-present"
	if got := queryProxyGroupSelections(read, "parent", []string{"linked"}); got[0] != "" {
		t.Fatal("guessed missing selected member")
	}
	linked.group.now = a.Name()
	linked.group.members = []C.Proxy{a, b}
	if got := queryProxyGroupSelections(read, "parent", []string{"linked"}); got[0] != "" {
		t.Fatal("accepted ambiguous selected member")
	}
	// A replacement group using the same name is not the original child.
	proxies["linked"] = &readbackGroupProxy{group: &readbackGroup{name: "linked", kind: C.Selector, now: a.Name(), members: []C.Proxy{a}}}
	if got := queryProxyGroupSelections(read, "parent", []string{"linked"}); got[0] != "" {
		t.Fatal("accepted replacement group outside exact membership")
	}
}

func TestLinkedReadbackPreservesAmbiguityWithUnrequestedRows(t *testing.T) {
	leaf := sampleProxy("127.0.0.1:443", C.AnyTLS)
	child := &readbackGroupProxy{group: &readbackGroup{name: leaf.Name(), kind: C.Selector, now: leaf.Name(), members: []C.Proxy{leaf}}}
	root := &readbackGroupProxy{group: &readbackGroup{name: "parent", members: []C.Proxy{child, leaf, child}}}
	proxies := map[string]C.Proxy{"parent": root, leaf.Name(): child}
	read := func() map[string]C.Proxy { return proxies }
	got := queryProxyGroupSelections(read, "parent", []string{leaf.Name(), "absent", leaf.Name()})
	if len(got) != 3 || got[0] != "" || got[1] != "" || got[2] != "" {
		t.Fatalf("group/leaf collision or repeated member accepted: %v", got)
	}
	root.group.members = []C.Proxy{child}
	got = queryProxyGroupSelections(read, "parent", []string{leaf.Name(), "absent", leaf.Name()})
	if len(got) != 3 || got[0] != leaf.Name() || got[1] != "" || got[2] != leaf.Name() {
		t.Fatalf("request order or duplicate positions changed: %v", got)
	}
}

func BenchmarkLinkedReadbackLargeSubscription(b *testing.B) {
	leaf := sampleProxy("127.0.0.1:443", C.AnyTLS)
	child := &readbackGroupProxy{group: &readbackGroup{name: "child", kind: C.Selector, now: leaf.Name(), members: []C.Proxy{leaf}}}
	root := &readbackGroupProxy{group: &readbackGroup{name: "parent", members: []C.Proxy{child}}}
	for i := 0; i < 10000; i++ {
		root.group.members = append(root.group.members, &readbackGroupProxy{group: &readbackGroup{name: "unused-" + strconv.Itoa(i)}})
	}
	proxies := map[string]C.Proxy{"parent": root, "child": child}
	read := func() map[string]C.Proxy { return proxies }
	names := []string{"child"}
	b.ReportAllocs()
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		got := queryProxyGroupSelections(read, "parent", names)
		if got[0] != leaf.Name() {
			b.Fatal("lost current child")
		}
	}
}

func TestRouteDelayFreshnessIndependentFromNodeRTT(t *testing.T) {
	now := time.Unix(2000, 0)
	for _, tt := range []struct {
		name string
		age time.Duration
		value uint16
		alive bool
		wantMS int
		wantTTL int64
	}{
		{"fresh", time.Second, 42, true, 42, (displayDelayMaxAge-time.Second).Milliseconds()},
		{"last sub-ms", displayDelayMaxAge-time.Nanosecond, 42, true, 42, 1},
		{"expired", displayDelayMaxAge, 42, true, unknownDisplayDelay, 0},
		{"zero", 0, 0, true, unknownDisplayDelay, 0},
		{"unknown sentinel", 0, 65535, true, unknownDisplayDelay, 0},
		{"future", -time.Millisecond, 42, true, unknownDisplayDelay, 0},
		{"failure", 0, 42, false, unknownDisplayDelay, 0},
	} {
		t.Run(tt.name, func(t *testing.T) {
			rows := map[string]C.ProxyState{
				"exact": {Alive: tt.alive, History: []C.DelayHistory{{Time: now.Add(-tt.age), Delay: tt.value}}},
				"other": {Alive: true, History: []C.DelayHistory{{Time: now, Delay: 1}}},
			}
			ms, ttl := routeDelayReading(rows, "exact", now, time.Time{})
			if ms != tt.wantMS || ttl != tt.wantTTL {
				t.Fatalf("got %d/%d, want %d/%d", ms, ttl, tt.wantMS, tt.wantTTL)
			}
			if ms, ttl := routeDelayReading(rows, "missing", now, time.Time{}); ms != unknownDisplayDelay || ttl != 0 {
				t.Fatal("substituted another URL's history", ms, ttl)
			}
		})
	}
}


func TestHomeSelectedLeafFollowsCurrentGroup(t *testing.T) {
	node := sampleProxy("127.0.0.1:443", C.AnyTLS)
	auto := &readbackGroupProxy{group: &readbackGroup{name: "auto", kind: C.URLTest, now: node.Name(), members: []C.Proxy{node}}}
	root := &readbackGroupProxy{group: &readbackGroup{name: "rule", kind: C.Selector, now: "auto", members: []C.Proxy{auto}}}
	proxies := map[string]C.Proxy{"rule": root, "auto": auto}
	read := func() map[string]C.Proxy { return proxies }
	got, group, valid := selectedHomeLeaf(root, read)
	if got != node || group != auto.group || !valid() {
		t.Fatal("automatic provider leaf not resolved")
	}
	auto.group.now = "missing"
	if valid() {
		t.Fatal("stale selection accepted")
	}
	auto.group.now = node.Name()
	auto.group.members = []C.Proxy{node, sampleProxy("127.0.0.1:444", C.Vless)}
	if leaf, _, _ := selectedHomeLeaf(root, read); leaf != nil {
		t.Fatal("ambiguous member accepted")
	}
	auto.group.members = []C.Proxy{root}
	auto.group.now = root.Name()
	if leaf, _, _ := selectedHomeLeaf(root, read); leaf != nil {
		t.Fatal("cycle accepted")
	}
	auto.group.members = []C.Proxy{node}
	auto.group.now = node.Name()
	auto.group.kind = C.LoadBalance
	if leaf, _, _ := selectedHomeLeaf(root, read); leaf != nil {
		t.Fatal("load balance has no unique selected leaf")
	}
	auto.group.kind = C.URLTest
	_, _, verify := selectedHomeLeaf(root, read)
	proxies["auto"] = &readbackGroupProxy{group: auto.group}
	if verify() {
		t.Fatal("same-name replacement group accepted")
	}
}

func TestURLHistoryIsBoundToTheCurrentNetwork(t *testing.T) {
	// A fresh endpoint sample from Wi-Fi must not appear on cellular,
	// even when the provider and the test URL are unchanged.
	before := time.Now().Add(-time.Second)
	history := []C.DelayHistory{{Time: before, Delay: 42}}
	rows := map[string]C.ProxyState{"same": {Alive: true, History: history}}
	InvalidateNodeDelays()
	path := nodes.scope(nil).pathSince
	if ms, ttl := routeDelayReading(rows, "same", time.Now(), path); ms != unknownDisplayDelay || ttl != 0 {
		t.Fatalf("old path result survived change: %d/%d", ms, ttl)
	}
	if history[0].Delay != 42 {
		t.Fatal("display must not mutate provider history")
	}
	history[0] = C.DelayHistory{Time: path.Add(time.Millisecond), Delay: 87}
	if ms, ttl := routeDelayReading(rows, "same", path.Add(time.Second), path); ms != 87 || ttl <= 0 {
		t.Fatalf("fresh result discarded: %d/%d", ms, ttl)
	}
}

// Direct RTT and website latency are not interchangeable. Sort each class
// numerically without treating invalid/stale samples or local actions as RTTs.
func TestLatencySortMatchesDisplayedMeasurement(t *testing.T) {
	rows := []*Proxy{
		{Name: "unknown-first", NodeDelay: 1, NodeTestState: "measured", NodeDelayKind: "invalid", NodeFreshForMs: 1000, Delay: unknownDisplayDelay},
		{Name: "proxy-slow", Delay: 600, RouteFreshForMs: 1000},
		{Name: "direct-slow", NodeDelay: 250, NodeTestState: "measured", NodeDelayKind: "tcp", NodeFreshForMs: 1000, Delay: 1, RouteFreshForMs: 1000},
		{Name: "expired", NodeDelay: 1, NodeTestState: "measured", NodeDelayKind: "tcp", NodeFreshForMs: 0, Delay: 4, RouteFreshForMs: 0},
		{Name: "direct-fast", NodeDelay: 73, NodeTestState: "measured", NodeDelayKind: "quic", NodeFreshForMs: 1000},
		{Name: "proxy-fast", NodeDelay: 1, NodeTestState: "failed", NodeDelayKind: "tcp", NodeFreshForMs: 1000, Delay: 20, RouteFreshForMs: 1000},
		{Name: "builtin", Type: "Direct", Delay: 1, RouteFreshForMs: 1000},
		{Name: "group", IsGroup: true, Delay: 1, RouteFreshForMs: 1000},
		{Name: "proxy-equal", Delay: 20, RouteFreshForMs: 1000},
	}
	sort.Stable(&sortableProxyList{list: rows, less: lessDisplayLatency})
	want := []string{"direct-fast", "direct-slow", "proxy-fast", "proxy-equal", "proxy-slow", "unknown-first", "expired", "builtin", "group"}
	for i, name := range want {
		if rows[i].Name != name {
			t.Fatalf("row %d = %s, want %s", i, rows[i].Name, name)
		}
	}
}


func TestFreshSiteFailureDoesNotLeadLatencySort(t *testing.T) {
	failed := &Proxy{NodeDelay: 3, NodeDelayKind: "tcp", NodeFreshForMs: 1000, NodeTestState: "measured",
		Delay: unknownDisplayDelay, RouteTestFailed: true, RouteFreshForMs: 1000}
	healthy := &Proxy{Delay: 230, RouteFreshForMs: 1000}
	if !lessDisplayLatency(healthy, failed) {
		t.Fatal("fast endpoint masked failed website request")
	}
	failed.RouteFreshForMs = 0
	if !lessDisplayLatency(failed, healthy) {
		t.Fatal("expired website failure hid a current endpoint RTT")
	}
}

func TestRouteFailureOnlyFromExactFreshZeroHistory(t *testing.T) {
	now := time.Unix(2000, 0)
	path := now.Add(-time.Minute)
	for _, tt := range []struct {
		name string
		alive bool
		ms uint16
		when time.Time
		url string
		wantFailed bool
	}{
		{"exact failed", false, 0, now, "exact", true},
		{"other URL", false, 0, now, "different", false},
		{"pre-network change", false, 0, path.Add(-time.Second), "exact", false},
		{"expired", false, 0, now.Add(-displayDelayMaxAge), "exact", false},
		{"future", false, 0, now.Add(time.Second), "exact", false},
		{"alive zero", true, 0, now, "exact", false},
		{"mixed readback", false, 20, now, "exact", false},
	} {
		t.Run(tt.name, func(t *testing.T) {
			history := map[string]C.ProxyState{
				"exact": {Alive: tt.alive, History: []C.DelayHistory{{Time: tt.when, Delay: tt.ms}}},
			}
			ms, ttl, failed := routeTestReading(history, tt.url, now, path)
			if ms != unknownDisplayDelay || failed != tt.wantFailed || (ttl > 0) != tt.wantFailed {
				t.Fatalf("incorrect route failure evidence: %d, %d, %t", ms, ttl, failed)
			}
		})
	}
}

func TestCachedAutomaticChoiceCannotBorrowSameNameReplacement(t *testing.T) {
	old := sampleProxy("127.0.0.1:443", C.AnyTLS)
	replacement := sampleProxy("127.0.0.1:444", C.AnyTLS)
	auto := &readbackGroupProxy{group: &readbackGroup{name: "auto", kind: C.URLTest,
		now: old.Name(), members: []C.Proxy{old}, cached: old}}
	root := &readbackGroupProxy{group: &readbackGroup{name: "rule", kind: C.Selector,
		now: "auto", members: []C.Proxy{auto}}}
	proxies := map[string]C.Proxy{"rule": root, "auto": auto}
	read := func() map[string]C.Proxy { return proxies }
	_, _, valid := selectedHomeLeaf(root, read)
	if !valid() || confirmedGroupSelection(auto.group) != old.Name() {
		t.Fatal("initial choice missing")
	}
	auto.group.members = []C.Proxy{replacement}
	if valid() || confirmedGroupSelection(auto.group) != "" {
		t.Fatal("cached stale automatic choice was accepted by name")
	}
	if got := queryProxyGroupSelections(read, "rule", []string{"auto"}); got[0] != "" {
		t.Fatal("stale automatic child leaked into linked readback")
	}
	if leaf, _, _ := selectedHomeLeaf(root, read); leaf != nil {
		t.Fatal("old cached choice borrowed replacement leaf's measurements")
	}
	auto.group.cached = replacement
	if leaf, _, verify := selectedHomeLeaf(root, read); leaf != replacement || !verify() {
		t.Fatal("current replacement remained hidden after actual cache changed")
	}
}

func TestLinkedReadbackDoesNotPublishRemovedMember(t *testing.T) {
	leaf := sampleProxy("127.0.0.1:443", C.AnyTLS)
	child := &readbackGroupProxy{group: &readbackGroup{name: "auto", kind: C.URLTest, now: leaf.Name(), members: []C.Proxy{leaf}}}
	parent := &readbackGroupProxy{group: &readbackGroup{name: "parent", kind: C.Selector, now: child.Name(), members: []C.Proxy{child}}}
	active := map[string]C.Proxy{"parent": parent, "auto": child}
	read := func() map[string]C.Proxy { return active }
	child.group.onUnwrap = func() {
		// The group objects are unchanged, but the relationship disappeared.
		parent.group.members = nil
	}
	if got := queryProxyGroupSelections(read, "parent", []string{"auto"}); got[0] != "" {
		t.Fatal("published a child removed during readback")
	}
	child.group.onUnwrap = nil
	parent.group.members = []C.Proxy{child}
	if got := queryProxyGroupSelections(read, "parent", []string{"auto"}); got[0] != leaf.Name() {
		t.Fatal("failed to recover current child after membership returned")
	}
}


type historyRowProxy struct {
	C.Proxy
	history func() map[string]C.ProxyState
}

func (p *historyRowProxy) ExtraDelayHistories() map[string]C.ProxyState { return p.history() }

type historyReadbackGroup struct {
	readbackGroup
}

func (g *historyReadbackGroup) MarshalJSON() ([]byte, error) {
	return []byte(`{"testUrl":"https://target.invalid/204"}`), nil
}
func (g *historyReadbackGroup) Providers() []CP.ProxyProvider { return nil }

type historyGroupProxy struct {
	C.Proxy
	group *historyReadbackGroup
}

func (p *historyGroupProxy) Name() string { return p.group.name }
func (p *historyGroupProxy) Adapter() C.ProxyAdapter { return p.group }

func TestQueryProxyGroupReadsLatestRowWithoutBorrowingStaleHistory(t *testing.T) {
	clock := time.Now().Add(time.Second)
	const url = "https://target.invalid/204"
	row := &historyRowProxy{Proxy: sampleProxy("127.0.0.1:443", C.Vless)}
	active := make(map[string]C.Proxy)
	group := &historyGroupProxy{group: &historyReadbackGroup{readbackGroup{
		name: "selected", kind: C.Selector, now: row.Name(), members: []C.Proxy{row},
	}}}
	active[group.Name()] = group
	read := func() map[string]C.Proxy { return active }
	readClock := func() time.Time { return clock }
	// A result finishes after the query begins, but before history is read.
	row.history = func() map[string]C.ProxyState {
		clock = clock.Add(time.Second)
		return map[string]C.ProxyState{
			url: {Alive: true, History: []C.DelayHistory{{Time: clock, Delay: 37}}},
		}
	}
	current := queryProxyGroup(read, group.Name(), Default, nil, readClock)
	if current == nil || len(current.Proxies) != 1 || current.Proxies[0].Delay != 37 {
		t.Fatalf("lost a valid result completed during the query: %+v", current)
	}
	// Reverse history publication order. Alive belongs to an unknown write.
	row.history = func() map[string]C.ProxyState {
		return map[string]C.ProxyState{
			url: {Alive: true, History: []C.DelayHistory{
				{Time: clock, Delay: 0}, {Time: clock.Add(-time.Millisecond), Delay: 25},
			}},
		}
	}
	current = queryProxyGroup(read, group.Name(), Delay, nil, readClock)
	if current == nil || current.Proxies[0].Delay != unknownDisplayDelay ||
		current.Proxies[0].RouteTestFailed || current.Proxies[0].RouteFreshForMs != 0 {
		t.Fatal("out-of-order URL history was reported as confirmed")
	}
	// A coherent newer success or failure can be read on the next query.
	row.history = func() map[string]C.ProxyState {
		return map[string]C.ProxyState{
			url: {Alive: false, History: []C.DelayHistory{
				{Time: clock.Add(-time.Millisecond), Delay: 25}, {Time: clock, Delay: 0},
			}},
		}
	}
	current = queryProxyGroup(read, group.Name(), Default, nil, readClock)
	if current == nil || !current.Proxies[0].RouteTestFailed {
		t.Fatal("coherent failure remained hidden")
	}
	// Profile replacement must invalidate the entire result.
	row.history = func() map[string]C.ProxyState {
		active[group.Name()] = &historyGroupProxy{group: group.group}
		return nil
	}
	if got := queryProxyGroup(read, group.Name(), Default, nil, readClock); got != nil {
		t.Fatal("old group published after replacement")
	}
}

func TestQueryProxyGroupRejectsSameNameMemberReplacement(t *testing.T) {
	clock := time.Now().Add(time.Second)
	const url = "https://target.invalid/204"
	row := &historyRowProxy{Proxy: sampleProxy("127.0.0.1:443", C.Vless)}
	replacement := &historyRowProxy{Proxy: sampleProxy("127.0.0.1:443", C.Vless)}
	group := &historyGroupProxy{group: &historyReadbackGroup{readbackGroup{
		name: "selected", kind: C.Selector, now: row.Name(), members: []C.Proxy{row},
	}}}
	active := map[string]C.Proxy{group.Name(): group}
	read := func() map[string]C.Proxy { return active }
	row.history = func() map[string]C.ProxyState {
		// Provider refresh, without changing the group or display name.
		group.group.members = []C.Proxy{replacement}
		return map[string]C.ProxyState{
			url: {Alive: true, History: []C.DelayHistory{{Time: clock, Delay: 11}}},
		}
	}
	replacement.history = func() map[string]C.ProxyState {
		return map[string]C.ProxyState{
			url: {Alive: true, History: []C.DelayHistory{{Time: clock, Delay: 37}}},
		}
	}
	if got := queryProxyGroup(read, group.Name(), Delay, nil, func() time.Time { return clock }); got != nil {
		t.Fatal("published old membership despite current same-name replacement")
	}
	got := queryProxyGroup(read, group.Name(), Delay, nil, func() time.Time { return clock })
	if got == nil || len(got.Proxies) != 1 || got.Proxies[0].Delay != 37 {
		t.Fatal("new membership did not recover on next read")
	}
	// A change after conversion, while obtaining the displayed current
	// selection, must also invalidate the group receipt.
	group.group.onUnwrap = func() {
		InvalidateNodeDelays()
		group.group.onUnwrap = nil
	}
	if got := queryProxyGroup(read, group.Name(), Delay, nil, func() time.Time { return clock }); got != nil {
		t.Fatal("published a group receipt from the retired network generation")
	}
}

func TestConvertProxiesInvalidatesEarlierDirectReceiptDuringHandoff(t *testing.T) {
	clock := time.Now()
	a := sampleProxy("127.0.0.1:443", C.Vless)
	b := sampleProxy("127.0.0.1:444", C.Vless)
	ConfigureNodeMeasurements([]map[string]any{{"name": "test", "type": "vless"}},
		map[string]C.Proxy{"test": a}, nil, nil)
	defer ConfigureNodeMeasurements(nil, nil, nil, nil)
	nodes.mu.Lock()
	target := nodes.eligible[a]
	nodes.samples[a] = nodeReading{at: clock, ms: 12, target: target}
	nodes.mu.Unlock()
	scope := nodes.scope(nil)
	if ms, _, state, _ := nodes.state(a, clock, scope); ms != 12 || state != "measured" {
		t.Fatal("fixture has no direct sample")
	}
	calls := 0
	rows := convertProxies([]C.Proxy{a, b}, nil, "", func() time.Time {
		calls++
		if calls == 2 {
			InvalidateNodeDelays()
		}
		return clock
	}, scope)
	if len(rows) != 2 {
		t.Fatal("rows disappeared")
	}
	for _, p := range rows {
		if p.NodeDelay != unknownDisplayDelay || p.NodeTestID != "" || p.NodeFreshForMs != 0 ||
			p.NodeDelayKind != "" || p.NodeTestState != "unavailable" {
			t.Fatalf("published retired direct receipt: %+v", p)
		}
	}
}
