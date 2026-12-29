package tunnel

import (
	C "github.com/metacubex/mihomo/constant"
	MT "github.com/metacubex/mihomo/tunnel"
	"reflect"
	"strconv"
	"strings"
	"testing"
)

func TestHomeCatalogueRuleGroupParity(t *testing.T) {
	cases := []struct {
		groups, manual []string
		saved, want    string
	}{
		{nil, nil, "saved", ""},
		{[]string{"auto", "manual", "second"}, []string{"manual", "second"}, "second", "second"},
		{[]string{"auto", "manual", "second"}, []string{"manual", "second"}, "auto", "manual"},
		{[]string{"auto", "fallback"}, nil, "fallback", "fallback"},
		{[]string{"auto", "fallback"}, nil, "missing", "auto"},
		{[]string{"GLOBAL", "manual"}, []string{"GLOBAL", "manual"}, "GLOBAL", "manual"},
		{[]string{"GLOBAL", "auto"}, []string{"GLOBAL"}, "GLOBAL", "GLOBAL"},
		{[]string{"only-manual"}, []string{"only-manual", "not-visible"}, "not-visible", "only-manual"},
	}
	for _, c := range cases {
		m := map[string]bool{}
		for _, x := range c.manual {
			m[x] = true
		}
		if got := homeRuleGroup(c.groups, m, c.saved); got != c.want {
			t.Fatalf("parity got %q want %q", got, c.want)
		}
	}
}
func TestHomeCatalogueBoundedProjectionRejectsFakeProductionProvider(t *testing.T) {
	pd := &loadedProviderFixture{name: "fixture"}
	if actualCatalogueProvider(pd) {
		t.Fatal("synthetic provider accepted by production gate")
	}
	names := make([]C.Proxy, 600)
	for i := range names {
		names[i] = fixtureHomeProviderLeaf(strings.Repeat("n", 500)+strconv.Itoa(i), pd.name, C.Vless)
	}
	pd.replace(names...)
	scope := fixtureHomeProviderScope(t, "", fixtureHomeProviderLeaf("DIRECT", "", C.Direct), pd)
	stamp, g, ok := observeProviderStamp(scope)
	if !ok {
		t.Fatal("fixture stamp unavailable")
	}
	if got, ok := projectObservedProviderNames(stamp, g, names); ok || got != nil {
		t.Fatal("name-byte cap exceeded")
	}
	big := make([]C.Proxy, 4097)
	for i := range big {
		big[i] = names[0]
	}
	pd.replace(big...)
	stamp, g, ok = observeProviderStamp(scope)
	if !ok {
		t.Fatal("fixture stamp unavailable")
	}
	before := pd.reads.Load()
	if got, ok := projectObservedProviderNames(stamp, g, names[:1]); ok || got != nil || pd.reads.Load() != before {
		t.Fatal("oversized source enumerated")
	}
}
func TestHomeCatalogueObservedFormattingMatchesLegacyWork(t *testing.T) {
	old := MT.Mode()
	MT.SetMode(MT.Rule)
	defer MT.SetMode(old)
	leaf := fixtureHomeProviderLeaf("Japan 1", "provider", C.Vless)
	peer := fixtureHomeProviderLeaf("US 2", "provider", C.Vless)
	type result struct {
		node                     *Proxy
		groups, unwraps, touches int
		providerReads            int32
	}
	run := func(observe bool) result {
		pd := &loadedProviderFixture{name: "provider"}
		pd.replace(leaf, peer)
		root, registry := countedHomeRoot(t, pd)
		row, obs := querySelectedHomeProxyObserved(root.Name(), MT.Rule, root, func() map[string]C.Proxy { return registry }, observe)
		if row == nil || row.Name != leaf.Name() {
			t.Fatal("legacy formatted leaf missing")
		}
		if observe {
			if p, ok := obs.snapshot(root); !ok || !sameProxyMembers(p, []C.Proxy{leaf, peer}) {
				t.Fatal("observation lost during formatting")
			}
		} else if obs != nil {
			t.Fatal("legacy path observed membership")
		}
		return result{row, root.group.proxies, root.group.unwraps, root.group.touched, pd.reads.Load()}
	}
	oldRead, newRead := run(false), run(true)
	if !reflect.DeepEqual(oldRead, newRead) || newRead.groups != 3 || newRead.unwraps != 6 || newRead.touches != 0 {
		t.Fatal("observation changed full formatting or original reads")
	}
}
