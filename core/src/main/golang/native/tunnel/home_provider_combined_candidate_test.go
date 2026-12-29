package tunnel

import (
	"reflect"
	"sync"
	"testing"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
	MT "github.com/metacubex/mihomo/tunnel"
)

type candidateCombinedScope struct {
	homeProviderScope
	ownerEpoch uint64
}
type candidateCombinedRequest struct {
	profile, group              string
	ownerEpoch, readyGeneration uint64
	mode                        MT.TunnelMode
}
type candidateCombinedProof struct {
	request                           candidateCombinedRequest
	token, sequence, observationEpoch uint64
}
type candidateCombinedResult struct {
	leaf      C.Proxy
	proof     candidateCombinedProof
	catalogue homeProviderObservation
}

func combinedStamp(req candidateCombinedRequest, v candidateCombinedScope, read func() map[string]C.Proxy) (homeProviderStamp, outboundgroup.ProxyGroup, bool) {
	if req.ownerEpoch == 0 || req.ownerEpoch != v.ownerEpoch || req.profile != v.profile || req.group != v.group || req.readyGeneration != v.readyGeneration || req.mode != v.mode || v.root == nil || read()[req.group] != v.root {
		return homeProviderStamp{}, nil, false
	}
	return observeProviderStamp(v.homeProviderScope)
}

// No group.Proxies or Unwrap here: only B's original bounded root observation
// and exact cached provider slot membership. Future production must share a
// single projection helper with the validated standalone candidate.
func projectObservedProviderNames(stamp homeProviderStamp, g outboundgroup.ProxyGroup, members []C.Proxy) ([]string, bool) {
	if len(members) == 0 || len(members) > maxObservedHomeMembers {
		return nil, false
	}
	total := 0
	for _, row := range stamp.providers {
		n := row.provider.Count()
		if n < 0 || n > 4096-total || row.provider.Version() != row.version {
			return nil, false
		}
		total += n
	}
	dynamic := map[C.Proxy]P.ProxyProvider{}
	namesOfProviders := map[string]P.ProxyProvider{}
	total = 0
	for _, row := range stamp.providers {
		pd := row.provider
		if pd.VehicleType() == P.Compatible {
			continue
		}
		namesOfProviders[pd.Name()] = pd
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
			if old, ok := dynamic[p]; ok && old != pd {
				return nil, false
			}
			dynamic[p] = pd
		}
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
		if old, ok := seen[p.Name()]; ok {
			if old != p {
				return nil, false
			}
			continue
		}
		seen[p.Name()] = p
		// Name equality is never proof of live member identity.
		if dynamic[p] == nil {
			if namesOfProviders[p.ProxyInfo().ProviderName] != nil {
				return nil, false
			}
			continue
		}
		if _, isGroup := p.Adapter().(outboundgroup.ProxyGroup); isGroup {
			continue
		}
		switch p.Type() {
		case C.Shadowsocks, C.ShadowsocksR, C.Vmess, C.Vless, C.Trojan, C.Hysteria, C.Hysteria2, C.Tuic, C.AnyTLS, C.Socks5, C.Http, C.WireGuard, C.Ssh, C.Snell, C.Mieru, C.Masque, C.Naive:
			names = append(names, p.Name())
		}
	}
	for _, row := range stamp.providers {
		if row.provider.Version() != row.version {
			return nil, false
		}
	}
	return names, true
}

// One scope cache, no scheduling. Owner epoch is separate from the service
// readyGeneration; observationEpoch invalidates a read, not the cache key.
type candidateCombinedCache struct {
	mu              sync.Mutex
	ownerEpoch      uint64
	stamp           *homeProviderStamp
	token, sequence uint64
	available       bool
	names           []string
	proof           candidateCombinedProof
}

func (c *candidateCombinedCache) read(req candidateCombinedRequest, source func() candidateCombinedScope, registry func() map[string]C.Proxy, knownToken uint64, between func()) candidateCombinedResult {
	c.mu.Lock()
	defer c.mu.Unlock()
	stale := candidateCombinedResult{catalogue: homeProviderObservation{stale: true}}
	c.proof = candidateCombinedProof{} // revoke prior receipt even if new observation is rejected
	if c.sequence == ^uint64(0) {
		return stale
	}
	c.sequence++
	first := source()
	before, g, ok := combinedStamp(req, first, registry)
	if !ok {
		return stale
	}
	changed := c.stamp == nil || c.ownerEpoch != first.ownerEpoch || !c.stamp.equal(before)
	// This is exactly the existing selected-leaf validation sequence, minus
	// formatting. 'between' is a test hook simulating work during that window.
	leaf, _, valid, observed := selectedHomeLeafObserved(first.root, registry, changed)
	if leaf == nil || !valid() {
		return stale
	}
	if between != nil {
		between()
	}
	if !valid() {
		return stale
	}
	stale.leaf = leaf // sampled original selected leaf; never manufacture a selection
	last := source()
	after, _, ok := combinedStamp(req, last, registry)
	if !ok || last.observationEpoch != first.observationEpoch {
		return candidateCombinedResult{catalogue: homeProviderObservation{stale: true}}
	}
	if !before.equal(after) {
		return stale
	}
	if changed {
		names, available := []string(nil), false
		if members, ok := observed.snapshot(first.root); ok {
			names, available = projectObservedProviderNames(before, g, members)
		}
		last = source()
		after, _, ok = combinedStamp(req, last, registry)
		if !ok || last.observationEpoch != first.observationEpoch {
			return candidateCombinedResult{catalogue: homeProviderObservation{stale: true}}
		}
		if !before.equal(after) {
			return stale
		}
		if c.token == ^uint64(0) {
			return stale
		}
		c.token++
		c.ownerEpoch = first.ownerEpoch
		c.stamp = &before
		c.available = available
		c.names = nil
		if available {
			c.names = append([]string{}, names...)
		}
	}
	result := candidateCombinedResult{leaf: leaf, catalogue: homeProviderObservation{token: c.token, available: c.available}}
	if c.available {
		c.proof = candidateCombinedProof{request: req, token: c.token, sequence: c.sequence, observationEpoch: first.observationEpoch}
		result.proof = c.proof
		if knownToken != c.token {
			result.catalogue.names = append([]string{}, c.names...)
		}
	}
	return result
}

// Recheck after classification; no new leaf enumeration or provider refresh.
// Only the newest combined read's receipt may be confirmed. A state-mismatch
// permanently revokes this proof, even if an old label later reappears.
func (c *candidateCombinedCache) confirm(proof candidateCombinedProof, source func() candidateCombinedScope, registry func() map[string]C.Proxy) bool {
	c.mu.Lock()
	defer c.mu.Unlock()
	if proof.sequence == 0 || proof != c.proof || !c.available || c.stamp == nil || proof.token != c.token || proof.request.ownerEpoch != c.ownerEpoch {
		return false
	}
	for i := 0; i < 2; i++ {
		v := source()
		stamp, _, ok := combinedStamp(proof.request, v, registry)
		if !ok || v.observationEpoch != proof.observationEpoch || !c.stamp.equal(stamp) {
			c.proof = candidateCombinedProof{}
			return false
		}
	}
	return true
}

func TestCandidateCombinedHomeProviderReadUsesOnlyExistingRootObservation(t *testing.T) {
	pd := &loadedProviderFixture{name: "provider"}
	leaf := fixtureHomeProviderLeaf("Japan 1", pd.name, C.Vless)
	peer := fixtureHomeProviderLeaf("Singapore 2", pd.name, C.AnyTLS)
	pd.replace(leaf, peer)
	root, registryMap := countedHomeRoot(t, pd)
	registry := func() map[string]C.Proxy { return registryMap }
	v := candidateCombinedScope{homeProviderScope: homeProviderScope{profile: "fixture", group: root.Name(), readyGeneration: 1, observationEpoch: 1, mode: MT.Rule, root: root, registered: map[string]P.ProxyProvider{pd.Name(): pd}, controllerSafe: true}, ownerEpoch: 1}
	source := func() candidateCombinedScope { return v }
	req := candidateCombinedRequest{v.profile, v.group, v.ownerEpoch, v.readyGeneration, v.mode}
	c := &candidateCombinedCache{}
	r := c.read(req, source, registry, 0, nil)
	if r.leaf != leaf || r.catalogue.stale || !r.catalogue.available || !reflect.DeepEqual(r.catalogue.names, []string{"Japan 1", "Singapore 2"}) {
		t.Fatal("combined read did not use confirmed root members")
	}
	if root.group.proxies != 3 || root.group.unwraps != 6 || root.group.touched != 0 {
		t.Fatal("observer added original group work")
	}
	reads, groups, unwraps := pd.reads.Load(), root.group.proxies, root.group.unwraps
	if !c.confirm(r.proof, source, registry) || pd.reads.Load() != reads || root.group.proxies != groups || root.group.unwraps != unwraps {
		t.Fatal("token confirmation enumerated members")
	}
	next := c.read(req, source, registry, r.catalogue.token, nil)
	if next.leaf != leaf || !next.catalogue.available || next.catalogue.token != r.catalogue.token || next.catalogue.names != nil || pd.reads.Load() != reads || root.group.proxies-groups != 3 || root.group.unwraps-unwraps != 6 {
		t.Fatal("unchanged provider repeated projection or changed selected leaf")
	}
	if c.confirm(r.proof, source, registry) || !c.confirm(next.proof, source, registry) {
		t.Fatal("old read proof replay accepted")
	}
	// Group selection remains the same exact leaf, but sibling replacement in
	// the existing read window must invalidate only dynamic catalogue metadata.
	bad := c.read(req, source, registry, next.catalogue.token, func() { pd.replace(leaf, fixtureHomeProviderLeaf("US 3", pd.name, C.AnyTLS)) })
	if bad.leaf != leaf || !bad.catalogue.stale || bad.catalogue.available || c.confirm(next.proof, source, registry) {
		t.Fatal("sibling replacement escaped or selected leaf changed")
	}
	good := c.read(req, source, registry, next.catalogue.token, nil)
	if good.leaf != leaf || !good.catalogue.available || good.catalogue.token == next.catalogue.token || !reflect.DeepEqual(good.catalogue.names, []string{"Japan 1", "US 3"}) {
		t.Fatal("new actual version not projected")
	}
	pd.replace(leaf, peer)
	if c.confirm(good.proof, source, registry) {
		t.Fatal("provider changed after projection but stale token confirmed")
	}
}
func TestCandidateCombinedHomeOwnerAndReadyScopeCannotReuseReceipt(t *testing.T) {
	pd := &loadedProviderFixture{name: "provider"}
	leaf := fixtureHomeProviderLeaf("Japan", pd.name, C.AnyTLS)
	pd.replace(leaf)
	root, registryMap := countedHomeRoot(t, pd)
	registry := func() map[string]C.Proxy { return registryMap }
	v := candidateCombinedScope{homeProviderScope: homeProviderScope{profile: "fixture", group: root.Name(), readyGeneration: 1, observationEpoch: 1, mode: MT.Rule, root: root, registered: map[string]P.ProxyProvider{pd.Name(): pd}, controllerSafe: true}, ownerEpoch: 1}
	source := func() candidateCombinedScope { return v }
	req := candidateCombinedRequest{v.profile, v.group, v.ownerEpoch, v.readyGeneration, v.mode}
	c := &candidateCombinedCache{}
	first := c.read(req, source, registry, 0, nil)
	if !first.catalogue.available || !c.confirm(first.proof, source, registry) {
		t.Fatal("initial read missing")
	}
	v.ownerEpoch++ // even an identical same-name/root instance is new native owner scope
	calls := root.group.proxies
	if bad := c.read(req, source, registry, first.catalogue.token, nil); !bad.catalogue.stale || bad.leaf != nil || root.group.proxies != calls || c.confirm(first.proof, source, registry) {
		t.Fatal("old owner read entered group")
	}
	req.ownerEpoch = v.ownerEpoch
	next := c.read(req, source, registry, first.catalogue.token, nil)
	if !next.catalogue.available || next.catalogue.token == first.catalogue.token {
		t.Fatal("new owner reused old token")
	}
	v.readyGeneration++
	if c.confirm(next.proof, source, registry) {
		t.Fatal("changed service readiness accepted")
	}
	req.readyGeneration = v.readyGeneration
	active := c.read(req, source, registry, 0, nil)
	if !active.catalogue.available {
		t.Fatal("new ready generation not accepted")
	}
	v.observationEpoch++
	if c.confirm(active.proof, source, registry) {
		t.Fatal("old observation epoch accepted")
	}
	// Same actual catalogue can reuse the classification token after fresh read.
	fresh := c.read(req, source, registry, active.catalogue.token, nil)
	if !fresh.catalogue.available || fresh.catalogue.token != active.catalogue.token || fresh.catalogue.names != nil {
		t.Fatal("physical path needlessly rebuilt catalogue")
	}
	v.controllerSafe = false
	calls = root.group.proxies
	if denied := c.read(req, source, registry, fresh.catalogue.token, nil); !denied.catalogue.stale || root.group.proxies != calls || c.confirm(fresh.proof, source, registry) {
		t.Fatal("external controller scope allowed")
	}
}
