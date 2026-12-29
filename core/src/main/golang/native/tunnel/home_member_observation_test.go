package tunnel

import (
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	C "github.com/metacubex/mihomo/constant"
	"testing"
)

// Counting wrapper around an actual pinned Mihomo group: observe only explicit
// group.Proxies/Unwrap, while the actual Selector still executes its own cached
// reads. Underlying loadedProviderFixture forbids Touch/Update/HealthCheck.
type countedHomeObservationGroup struct {
	outboundgroup.ProxyGroup
	proxies, unwraps, touched int
}

func (g *countedHomeObservationGroup) Proxies() []C.Proxy {
	g.proxies++
	return g.ProxyGroup.Proxies()
}
func (g *countedHomeObservationGroup) Unwrap(m *C.Metadata, touch bool) C.Proxy {
	g.unwraps++
	if touch {
		g.touched++
	}
	return g.ProxyGroup.Unwrap(m, touch)
}

func (g *countedHomeObservationGroup) EmptyFallback() C.Proxy {
	// Forward the real pinned Selector method; fixture must not invent fallback.
	return g.ProxyGroup.(interface{ EmptyFallback() C.Proxy }).EmptyFallback()
}

type countedHomeObservationProxy struct {
	C.Proxy
	group *countedHomeObservationGroup
}

func (p *countedHomeObservationProxy) Adapter() C.ProxyAdapter { return p.group }
func countedHomeRoot(t *testing.T, pd *loadedProviderFixture) (*countedHomeObservationProxy, map[string]C.Proxy) {
	t.Helper()
	scope := fixtureHomeProviderScope(t, "", fixtureHomeProviderLeaf("DIRECT", "", C.Direct), pd)
	g := &countedHomeObservationGroup{ProxyGroup: scope.root.Adapter().(outboundgroup.ProxyGroup)}
	root := &countedHomeObservationProxy{Proxy: scope.root, group: g}
	return root, map[string]C.Proxy{root.Name(): root}
}
func TestHomeMemberObservationNoExtraActualGroupReads(t *testing.T) {
	a := fixtureHomeProviderLeaf("Japan 1", "provider", C.Vless)
	b := fixtureHomeProviderLeaf("Singapore 2", "provider", C.AnyTLS)
	type reads struct {
		proxies, unwraps, touched int
		providerReads             int32
	}
	run := func(enabled bool) reads {
		pd := &loadedProviderFixture{name: "provider"}
		pd.replace(a, b)
		root, registry := countedHomeRoot(t, pd)
		read := func() map[string]C.Proxy { return registry }
		var leaf C.Proxy
		var group outboundgroup.ProxyGroup
		var valid func() bool
		var observed *homeRootMembership
		if enabled {
			leaf, group, valid, observed = selectedHomeLeafObserved(root, read, true)
		} else {
			leaf, group, valid = selectedHomeLeaf(root, read)
		}
		if leaf != a || group != root.group {
			t.Fatal("selected leaf changed")
		}
		if enabled {
			if _, ok := observed.snapshot(root); ok {
				t.Fatal("unverified membership escaped")
			}
		}
		// Same two validation passes as QuerySelectedHomeProxy, before and after
		// formatting actual node readback. Observer can't add provider reads.
		if !valid() || !valid() {
			t.Fatal("selected leaf lost verification")
		}
		if enabled {
			got, ok := observed.snapshot(root)
			if !ok || !sameProxyMembers(got, []C.Proxy{a, b}) {
				t.Fatal("wrong observed root members")
			}
			got[0] = nil
			if next, ok := observed.snapshot(root); !ok || next[0] != a {
				t.Fatal("mutable snapshot escaped")
			}
			if _, ok := observed.snapshot(b); ok {
				t.Fatal("foreign group accepted")
			}
		}
		return reads{root.group.proxies, root.group.unwraps, root.group.touched, pd.reads.Load()}
	}
	baseline, observed := run(false), run(true)
	if baseline != observed || baseline.proxies != 3 || baseline.unwraps != 6 || baseline.touched != 0 || baseline.providerReads <= 0 {
		t.Fatalf("observer added group/provider work: baseline=%+v observed=%+v", baseline, observed)
	}
}
func TestHomeMemberObservationRejectsChangedSiblingWithoutChangingSelectedLeaf(t *testing.T) {
	pd := &loadedProviderFixture{name: "provider"}
	leaf := fixtureHomeProviderLeaf("Japan 1", pd.name, C.AnyTLS)
	original := fixtureHomeProviderLeaf("Singapore 2", pd.name, C.Vless)
	pd.replace(leaf, original)
	root, registry := countedHomeRoot(t, pd)
	read := func() map[string]C.Proxy { return registry }
	selected, _, valid, observed := selectedHomeLeafObserved(root, read, true)
	if selected != leaf || !valid() {
		t.Fatal("initial actual selection missing")
	}
	if _, ok := observed.snapshot(root); !ok {
		t.Fatal("initial observation missing")
	}
	replacement := fixtureHomeProviderLeaf("Singapore 2", pd.name, C.Vless)
	pd.replace(leaf, replacement)
	if !valid() {
		t.Fatal("metadata invalidation changed real selection validity")
	}
	if _, ok := observed.snapshot(root); ok || observed.members != nil {
		t.Fatal("same-name replacement sibling escaped")
	}
	pd.replace(leaf, original)
	if !valid() {
		t.Fatal("restored members changed actual selection")
	}
	if _, ok := observed.snapshot(root); ok {
		t.Fatal("retired observation resurrected")
	}
	// New observation is independent; same-name new registry root invalidates it.
	_, _, verify, current := selectedHomeLeafObserved(root, read, true)
	if !verify() {
		t.Fatal("new observation failed")
	}
	registry[root.Name()] = &countedHomeObservationProxy{Proxy: root.Proxy, group: root.group}
	if verify() {
		t.Fatal("original selection verification accepted wrong root")
	}
	if _, ok := current.snapshot(root); ok {
		t.Fatal("old root still observable")
	}
}
func TestHomeMemberObservationBoundsWithoutChangingSelection(t *testing.T) {
	pd := &loadedProviderFixture{name: "provider"}
	selected := fixtureHomeProviderLeaf("Japan 1", pd.name, C.AnyTLS)
	other := fixtureHomeProviderLeaf("US other", pd.name, C.Vless)
	members := make([]C.Proxy, maxObservedHomeMembers+1)
	members[0] = selected
	for i := 1; i < len(members); i++ {
		members[i] = other
	}
	pd.replace(members...)
	root, registry := countedHomeRoot(t, pd)
	read := func() map[string]C.Proxy { return registry }
	before, _, check := selectedHomeLeaf(root, read)
	if before != selected || !check() {
		t.Fatal("original selection unexpectedly changed")
	}
	leaf, _, valid, observed := selectedHomeLeafObserved(root, read, true)
	if leaf != before || !valid() {
		t.Fatal("oversize observation affected selected node")
	}
	if got, ok := observed.snapshot(root); ok || got != nil || observed.members != nil {
		t.Fatal("oversize observation was copied/exposed")
	}
}
func TestHomeMemberObservationOnlyRootAndInvalidShortCircuit(t *testing.T) {
	leaf := sampleProxy("127.0.0.1:443", C.AnyTLS)
	auto := &readbackGroupProxy{group: &readbackGroup{name: "auto", kind: C.URLTest, now: leaf.Name(), members: []C.Proxy{leaf}}}
	root := &readbackGroupProxy{group: &readbackGroup{name: "rule", kind: C.Selector, now: auto.Name(), members: []C.Proxy{auto}}}
	registry := map[string]C.Proxy{"rule": root, "auto": auto}
	read := func() map[string]C.Proxy { return registry }
	got, group, valid, observed := selectedHomeLeafObserved(root, read, true)
	if got != leaf || group != auto.group || !valid() {
		t.Fatal("nested existing selection changed")
	}
	if members, ok := observed.snapshot(root); !ok || !sameProxyMembers(members, []C.Proxy{auto}) {
		t.Fatal("unrelated nested provider leaked into root snapshot")
	}
	auto.group.now = "missing"
	if valid() {
		t.Fatal("stale nested selection accepted")
	}
	if _, ok := observed.snapshot(root); ok {
		t.Fatal("invalid chain retained root observation")
	}
	// A failed/unsupported choice retains the original short circuit, even with
	// an observer. The group Proxies getter must not be read for a nil choice.
	g := &countedHomeObservationGroup{ProxyGroup: &readbackGroup{name: "empty", kind: C.Selector, now: "", members: nil}}
	calls := 0
	if got := confirmedGroupMemberObserved(g, func([]C.Proxy) { calls++ }); got != nil || g.proxies != 0 || g.unwraps != 1 || calls != 0 {
		t.Fatal("failed selection trigger changed")
	}
	g.ProxyGroup = &readbackGroup{name: "balance", kind: C.LoadBalance}
	if got := confirmedGroupMemberObserved(g, func([]C.Proxy) { calls++ }); got != nil || g.proxies != 0 || g.unwraps != 1 || calls != 0 {
		t.Fatal("unsupported group observed")
	}
	noRead := func() map[string]C.Proxy { t.Fatal("nil root read registry"); return nil }
	if leaf, _, valid := selectedHomeLeaf(nil, noRead); leaf != nil || valid() {
		t.Fatal("nil legacy root accepted")
	}
	if leaf, _, valid, obs := selectedHomeLeafObserved(nil, noRead, true); leaf != nil || valid() || !obs.rejected {
		t.Fatal("nil observed root accepted")
	}
	// An irrelevant nil sibling was previously ignored for exact selected leaf;
	// reject metadata without converting that into a selected-leaf failure.
	cleanLeaf := sampleProxy("127.0.0.1:444", C.AnyTLS)
	nilSiblingRoot := &readbackGroupProxy{group: &readbackGroup{name: "nil-sibling", kind: C.Selector, now: cleanLeaf.Name(), members: []C.Proxy{cleanLeaf, nil}}}
	nilSiblingRead := func() map[string]C.Proxy { return map[string]C.Proxy{nilSiblingRoot.Name(): nilSiblingRoot} }
	old, _, oldValid := selectedHomeLeaf(nilSiblingRoot, nilSiblingRead)
	newLeaf, _, newValid, obs := selectedHomeLeafObserved(nilSiblingRoot, nilSiblingRead, true)
	if old != cleanLeaf || newLeaf != old || !oldValid() || !newValid() {
		t.Fatal("nil sibling altered old selected-leaf semantics")
	}
	if _, ok := obs.snapshot(nilSiblingRoot); ok {
		t.Fatal("nil sibling observed")
	}
}
