package tunnel

import (
	"errors"
	"reflect"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"unicode"
	"unicode/utf8"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	impl "github.com/metacubex/mihomo/adapter/provider"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
	MT "github.com/metacubex/mihomo/tunnel"
)

// Test-only candidate; source would have to come from the actual loaded
// profile under service/profile-load locks and with external control disabled.
type homeProviderScope struct {
	profile, group                    string
	readyGeneration, observationEpoch uint64
	mode                              MT.TunnelMode
	root                              C.Proxy
	registered                        map[string]P.ProxyProvider
	controllerSafe                    bool
}
type providerVersionStamp struct {
	provider P.ProxyProvider
	version  uint32
}
type homeProviderStamp struct {
	profile, group string
	generation     uint64
	mode           MT.TunnelMode
	root           C.Proxy
	providers      []providerVersionStamp
}

func (a homeProviderStamp) equal(b homeProviderStamp) bool {
	if a.profile != b.profile || a.group != b.group || a.generation != b.generation || a.mode != b.mode || a.root != b.root || len(a.providers) != len(b.providers) {
		return false
	}
	for i, v := range a.providers {
		if v != b.providers[i] {
			return false
		}
	}
	return true
}
func staticHomeProviderName(name string) bool {
	return len(name) > 0 && len(name) <= 512 && strings.TrimSpace(name) != "" && utf8.ValidString(name) && strings.IndexFunc(name, unicode.IsControl) < 0
}
func observeProviderStamp(v homeProviderScope) (homeProviderStamp, outboundgroup.ProxyGroup, bool) {
	if !v.controllerSafe || v.profile == "" || v.readyGeneration == 0 || v.root == nil || v.root.Name() != v.group || !staticHomeProviderName(v.group) ||
		(v.mode != MT.Rule && v.mode != MT.Global) || (v.mode == MT.Global) != (v.group == "GLOBAL") {
		return homeProviderStamp{}, nil, false
	}
	g, ok := v.root.Adapter().(outboundgroup.ProxyGroup)
	if !ok || g.Name() != v.group || (g.Hidden() && v.group != "GLOBAL") {
		return homeProviderStamp{}, nil, false
	}
	providers := g.Providers()
	if len(providers) > 128 {
		return homeProviderStamp{}, nil, false
	}
	stamp := homeProviderStamp{profile: v.profile, group: v.group, generation: v.readyGeneration, mode: v.mode, root: v.root}
	seen := map[P.ProxyProvider]bool{}
	for _, pd := range providers {
		if pd == nil || seen[pd] || !staticHomeProviderName(pd.Name()) || v.registered[pd.Name()] != pd {
			return homeProviderStamp{}, nil, false
		}
		seen[pd] = true
		switch pd.VehicleType() {
		case P.HTTP, P.File, P.Inline, P.Compatible:
		default:
			return homeProviderStamp{}, nil, false
		}
		stamp.providers = append(stamp.providers, providerVersionStamp{pd, pd.Version()})
	}
	return stamp, g, true
}
func collectLoadedProviderNames(stamp homeProviderStamp, g outboundgroup.ProxyGroup) ([]string, bool) {
	// Reject known excess before upstream GroupBase can enumerate/filter it.
	total := 0
	for _, row := range stamp.providers {
		pd := row.provider
		n := pd.Count()
		if n < 0 || n > 4096-total || pd.Version() != row.version {
			return nil, false
		}
		total += n
	}
	dynamic := map[C.Proxy]P.ProxyProvider{}
	total = 0
	for _, row := range stamp.providers {
		pd := row.provider
		if pd.VehicleType() == P.Compatible {
			continue
		}
		if pd.Version() != row.version {
			return nil, false
		}
		pp := pd.Proxies()
		if len(pp) > 4096-total || pd.Version() != row.version {
			return nil, false
		}
		total += len(pp)
		for _, p := range pp {
			if p == nil || !staticHomeProviderName(p.Name()) || p.ProxyInfo().ProviderName != pd.Name() {
				return nil, false
			}
			if old, exists := dynamic[p]; exists && old != pd {
				return nil, false
			}
			dynamic[p] = pd
		}
	}
	for _, row := range stamp.providers {
		if row.provider.Version() != row.version {
			return nil, false
		}
	}
	// Pinned group Proxies uses GetProxies(false), purely local. No Touch,
	// Update, Initial or HealthCheck. A concurrent replacement may still make
	// upstream filtering work larger; stamp/order recheck rejects such a read.
	members := append([]C.Proxy(nil), g.Proxies()...)
	if len(members) > 4096 {
		return nil, false
	}
	fb, ok := g.(interface{ EmptyFallback() C.Proxy })
	if !ok {
		return nil, false
	}
	if len(members) == 1 && members[0] == fb.EmptyFallback() && dynamic[members[0]] != nil {
		return nil, false
	}
	seen := map[string]C.Proxy{}
	names := make([]string, 0)
	for _, p := range members {
		if p == nil || !staticHomeProviderName(p.Name()) {
			return nil, false
		}
		if old, exists := seen[p.Name()]; exists {
			if old != p {
				return nil, false
			}
			continue
		}
		seen[p.Name()] = p
		if dynamic[p] == nil {
			continue
		}
		if _, group := p.Adapter().(outboundgroup.ProxyGroup); group {
			continue
		}
		switch p.Type() {
		case C.Shadowsocks, C.ShadowsocksR, C.Vmess, C.Vless, C.Trojan, C.Hysteria, C.Hysteria2, C.Tuic, C.AnyTLS, C.Socks5, C.Http, C.WireGuard, C.Ssh, C.Snell, C.Mieru, C.Masque, C.Naive:
			names = append(names, p.Name())
		}
	}
	if !sameProxyMembers(members, g.Proxies()) {
		return nil, false
	}
	return names, true
}

// One bounded cache, no periodic task. Names never cross Binder. A verified
// scope/token projects via the existing common RouteRegionCatalog in service.
type homeProviderObservation struct {
	token     uint64
	available bool
	stale     bool
	names     []string
}
type homeProviderCache struct {
	mu        sync.Mutex
	stamp     *homeProviderStamp
	token     uint64
	available bool
	names     []string
}

func (c *homeProviderCache) read(source func() homeProviderScope, knownToken uint64) homeProviderObservation {
	c.mu.Lock()
	defer c.mu.Unlock()
	first := source()
	stamp, g, ok := observeProviderStamp(first)
	if !ok {
		return homeProviderObservation{stale: true}
	}
	changed := c.stamp == nil || !c.stamp.equal(stamp)
	var names []string
	var available bool
	if changed {
		names, available = collectLoadedProviderNames(stamp, g)
	}
	last := source()
	after, _, ok := observeProviderStamp(last)
	if !ok || last.observationEpoch != first.observationEpoch || !after.equal(stamp) {
		return homeProviderObservation{stale: true}
	}
	if changed {
		if c.token == ^uint64(0) {
			return homeProviderObservation{stale: true}
		}
		c.token++
		c.stamp = &stamp
		c.available = available
		c.names = nil
		if available {
			c.names = append([]string{}, names...)
		}
	}
	r := homeProviderObservation{token: c.token, available: c.available}
	if c.available && knownToken != c.token {
		r.names = append([]string{}, c.names...)
	}
	return r
}

// Actual pinned Selector/Proxy/Base; this fake already-loaded provider models
// replacement, not downloading. All prohibited method invocations count.
type loadedProviderFixture struct {
	P.ProxyProvider
	name             string
	mu               sync.RWMutex
	members          []C.Proxy
	version          uint32
	reads, forbidden atomic.Int32
}

func (p *loadedProviderFixture) Name() string               { return p.name }
func (p *loadedProviderFixture) Type() P.ProviderType       { return P.Proxy }
func (p *loadedProviderFixture) VehicleType() P.VehicleType { return P.HTTP }
func (p *loadedProviderFixture) Version() uint32 {
	p.mu.RLock()
	defer p.mu.RUnlock()
	return p.version
}
func (p *loadedProviderFixture) Proxies() []C.Proxy {
	p.reads.Add(1)
	p.mu.RLock()
	defer p.mu.RUnlock()
	return append([]C.Proxy(nil), p.members...)
}
func (p *loadedProviderFixture) Count() int {
	p.mu.RLock()
	defer p.mu.RUnlock()
	return len(p.members)
}
func (p *loadedProviderFixture) Touch()       { p.forbidden.Add(1) }
func (p *loadedProviderFixture) HealthCheck() { p.forbidden.Add(1) }
func (p *loadedProviderFixture) Initial() error {
	p.forbidden.Add(1)
	return errors.New("network forbidden")
}
func (p *loadedProviderFixture) Update() error {
	p.forbidden.Add(1)
	return errors.New("network forbidden")
}
func (p *loadedProviderFixture) replace(members ...C.Proxy) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.members = append([]C.Proxy(nil), members...)
	p.version++
}
func fixtureHomeProviderLeaf(name, provider string, typ C.AdapterType) C.Proxy {
	return adapter.NewProxy(outbound.NewBase(outbound.BaseOption{Name: name, ProviderName: provider, Type: typ}))
}
func fixtureHomeProviderScope(t *testing.T, filter string, fallback C.Proxy, providers ...*loadedProviderFixture) homeProviderScope {
	t.Helper()
	registered := map[string]P.ProxyProvider{}
	members := make([]P.ProxyProvider, 0, len(providers))
	for _, p := range providers {
		registered[p.Name()] = p
		members = append(members, p)
		t.Cleanup(func() {
			if p.forbidden.Load() != 0 {
				t.Errorf("unexpected provider network/health action")
			}
		})
	}
	g, err := outboundgroup.NewSelector(outboundgroup.GroupCommonOption{Name: "home-manual", Filter: filter}, outboundgroup.SelectorOption{}, fallback, members)
	if err != nil {
		t.Fatal(err)
	}
	return homeProviderScope{profile: "fixture-profile", group: "home-manual", readyGeneration: 1, observationEpoch: 1, mode: MT.Rule, root: adapter.NewProxy(g), registered: registered, controllerSafe: true}
}
func TestLoadedProviderHomeCatalogueCachesVersions(t *testing.T) {
	a := &loadedProviderFixture{name: "provider-a"}
	a.replace(fixtureHomeProviderLeaf("Japan 1", a.name, C.Vless), fixtureHomeProviderLeaf("US 1", a.name, C.AnyTLS))
	scope := fixtureHomeProviderScope(t, "Japan|Singapore", fixtureHomeProviderLeaf("DIRECT", "", C.Direct), a)
	cache := &homeProviderCache{}
	source := func() homeProviderScope { return scope }
	first := cache.read(source, 0)
	if first.stale || !first.available || first.token == 0 || !reflect.DeepEqual(first.names, []string{"Japan 1"}) {
		t.Fatal("actual group filter/provider membership not honored")
	}
	reads := a.reads.Load()
	for i := 0; i < 25; i++ {
		r := cache.read(source, first.token)
		if r.stale || !r.available || r.token != first.token || r.names != nil {
			t.Fatal("same version resent/reclassified")
		}
	}
	if a.reads.Load() != reads {
		t.Fatal("same version enumerated members")
	}
	a.replace(fixtureHomeProviderLeaf("Japan 1", a.name, C.Vless), fixtureHomeProviderLeaf("Singapore 2", a.name, C.AnyTLS), fixtureHomeProviderLeaf("US 1", a.name, C.AnyTLS))
	next := cache.read(source, first.token)
	if next.stale || !next.available || next.token == first.token || !reflect.DeepEqual(next.names, []string{"Japan 1", "Singapore 2"}) {
		t.Fatal("provider replacement did not refresh exact group")
	}
	reads = a.reads.Load()
	scope.observationEpoch++
	same := cache.read(source, next.token)
	if same.stale || same.token != next.token || a.reads.Load() != reads {
		t.Fatal("physical epoch caused redundant catalogue scan")
	}
	scope.readyGeneration++
	changed := cache.read(source, next.token)
	if changed.stale || changed.token == next.token || !changed.available {
		t.Fatal("same profile reload not treated as new generation")
	}
	n := 0
	stale := cache.read(func() homeProviderScope {
		v := scope
		n++
		if n > 1 {
			v.observationEpoch++
		}
		return v
	}, changed.token)
	if !stale.stale || stale.available || stale.names != nil {
		t.Fatal("accepted stale observation")
	}
	scope.registered[a.name] = &loadedProviderFixture{name: a.name}
	bad := cache.read(source, changed.token)
	if !bad.stale || bad.available {
		t.Fatal("accepted replaced provider identity")
	}
}
func TestLoadedProviderHomeCatalogueRejectsAmbiguousAndFallback(t *testing.T) {
	a, b := &loadedProviderFixture{name: "a"}, &loadedProviderFixture{name: "b"}
	a.replace(fixtureHomeProviderLeaf("Japan", a.name, C.Vless))
	b.replace(fixtureHomeProviderLeaf("Japan", b.name, C.AnyTLS))
	scope := fixtureHomeProviderScope(t, "", fixtureHomeProviderLeaf("DIRECT", "", C.Direct), a, b)
	cache := &homeProviderCache{}
	source := func() homeProviderScope { return scope }
	first := cache.read(source, 0)
	if first.stale || first.available || first.names != nil {
		t.Fatal("ambiguous names escaped")
	}
	reads := a.reads.Load() + b.reads.Load()
	again := cache.read(source, first.token)
	if again.stale || again.available || again.token != first.token || a.reads.Load()+b.reads.Load() != reads {
		t.Fatal("deterministic rejection not cached")
	}
	ownFallback := fixtureHomeProviderLeaf("US 9", a.name, C.Vless)
	a.replace(ownFallback)
	scope = fixtureHomeProviderScope(t, "NeverMatches", ownFallback, a)
	r := cache.read(source, again.token)
	if r.stale || r.available || r.names != nil {
		t.Fatal("synthetic fallback counted as a provider label")
	}
}
func TestLoadedProviderHomeCatalogueRejectsKnownOversizeBeforeEnumeration(t *testing.T) {
	p := &loadedProviderFixture{name: "many"}
	leaf := fixtureHomeProviderLeaf("Japan", p.name, C.Vless)
	members := make([]C.Proxy, 4097)
	for i := range members {
		members[i] = leaf
	}
	p.replace(members...)
	scope := fixtureHomeProviderScope(t, "Japan", fixtureHomeProviderLeaf("DIRECT", "", C.Direct), p)
	cache := &homeProviderCache{}
	source := func() homeProviderScope { return scope }
	r := cache.read(source, 0)
	if r.stale || r.available || r.names != nil || p.reads.Load() != 0 {
		t.Fatal("oversize inventory enumerated or accepted")
	}
	r2 := cache.read(source, r.token)
	if r2.stale || r2.available || r2.token != r.token || p.reads.Load() != 0 {
		t.Fatal("oversize cached rejection lost")
	}
}
func TestLoadedProviderHomeCatalogueActualInlineSlot(t *testing.T) {
	leaf := fixtureHomeProviderLeaf("Japan 8", "inline-fixture", C.AnyTLS)
	hc := impl.NewHealthCheck(nil, "", 0, 0, true, nil)
	pd, err := impl.NewInlineProvider("inline-fixture", []map[string]any{{"name": "Japan 8"}}, func(_ []byte) ([]C.Proxy, error) { return []C.Proxy{leaf}, nil }, hc)
	if err != nil {
		t.Fatal(err)
	}
	defer pd.Close()
	g, err := outboundgroup.NewSelector(outboundgroup.GroupCommonOption{Name: "home-manual"}, outboundgroup.SelectorOption{}, fixtureHomeProviderLeaf("DIRECT", "", C.Direct), []P.ProxyProvider{pd})
	if err != nil {
		t.Fatal(err)
	}
	scope := homeProviderScope{profile: "fixture", group: "home-manual", readyGeneration: 1, observationEpoch: 1, mode: MT.Rule, root: adapter.NewProxy(g), registered: map[string]P.ProxyProvider{pd.Name(): pd}, controllerSafe: true}
	cache := &homeProviderCache{}
	r := cache.read(func() homeProviderScope { return scope }, 0)
	if r.stale || !r.available || !reflect.DeepEqual(r.names, []string{"Japan 8"}) {
		t.Fatal("real loaded inline slot omitted")
	}
}
