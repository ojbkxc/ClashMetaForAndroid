package tunnel

import (
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	impl "github.com/metacubex/mihomo/adapter/provider"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
	MT "github.com/metacubex/mihomo/tunnel"
	"strings"
	"unicode"
	"unicode/utf8"
)

// Scope must come from the actual loaded profile under service/profile-load
// locks, with external control disabled. Independently validated on read.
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

// No group.Proxies or Unwrap here: only B's original bounded root observation
// and exact cached provider slot membership. Dynamic metadata stays bounded.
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
	nameBytes := 0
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
			if len(p.Name()) > 256*1024-nameBytes {
				return nil, false
			}
			nameBytes += len(p.Name())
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

// Internal config->native read contract. Maps are the exact installed owner
// registries; live registries are independently read from the actual tunnel.
type HomeCatalogueScope struct {
	Profile                     string
	OwnerEpoch, ReadyGeneration uint64
	Roots                       map[string]C.Proxy
	Providers                   map[string]P.ProxyProvider
}
type homeDirectoryStamp struct {
	root     C.Proxy
	provider P.ProxyProvider
	version  uint32
}

func actualCatalogueProvider(p P.ProxyProvider) bool {
	switch v := p.(type) {
	case *impl.ProxySetProvider:
		return v != nil && (p.VehicleType() == P.HTTP || p.VehicleType() == P.File)
	case *impl.InlineProvider:
		return v != nil && p.VehicleType() == P.Inline
	case *impl.CompatibleProvider:
		return v != nil && p.VehicleType() == P.Compatible
	default:
		return false
	}
}
func strictHomeProvider(s HomeCatalogueScope, p P.ProxyProvider) bool {
	return p != nil && actualCatalogueProvider(p) && staticHomeProviderName(p.Name()) && s.Providers[p.Name()] == p && MT.Providers()[p.Name()] == p
}
func strictHomeRoot(s HomeCatalogueScope, group string) C.Proxy {
	if !staticHomeProviderName(group) {
		return nil
	}
	root := s.Roots[group]
	if root == nil || root.Name() != group || MT.Proxies()[group] != root {
		return nil
	}
	return root
}

// Exact HomeRouteReadback.ruleGroup parity, preserving order and excluding
// GLOBAL only in its first two manual preferences (same as Kotlin).
func homeRuleGroup(groups []string, manual map[string]bool, saved string) string {
	for _, g := range groups {
		if g == saved && manual[g] && g != "GLOBAL" {
			return g
		}
	}
	for _, g := range groups {
		if manual[g] && g != "GLOBAL" {
			return g
		}
	}
	for _, g := range groups {
		if g == saved {
			return g
		}
	}
	if len(groups) > 0 {
		return groups[0]
	}
	return ""
}

// Equivalent to existing QueryProxyGroupNames(true/false) for the pinned
// compatible GLOBAL directory, in one bounded slice read instead of two.
// Custom GLOBAL without this exact local shape is unsupported for this view.
func homeCatalogueGroup(s HomeCatalogueScope, mode MT.TunnelMode, exclude bool, saved string) (string, homeDirectoryStamp, bool) {
	if mode == MT.Global {
		return "GLOBAL", homeDirectoryStamp{}, strictHomeRoot(s, "GLOBAL") != nil
	}
	if mode != MT.Rule {
		return "", homeDirectoryStamp{}, false
	}
	root := strictHomeRoot(s, "GLOBAL")
	if root == nil {
		return "", homeDirectoryStamp{}, false
	}
	g, ok := root.Adapter().(outboundgroup.ProxyGroup)
	if !ok || g.Name() != "GLOBAL" {
		return "", homeDirectoryStamp{}, false
	}
	providers := g.Providers()
	if len(providers) == 0 || len(providers) > 128 {
		return "", homeDirectoryStamp{}, false
	}
	p := providers[0]
	if !strictHomeProvider(s, p) || p.VehicleType() != P.Compatible {
		return "", homeDirectoryStamp{}, false
	}
	v := p.Version()
	n := p.Count()
	if n < 0 || n > 4096 {
		return "", homeDirectoryStamp{}, false
	}
	pp := p.Proxies()
	if len(pp) > 4096 || p.Version() != v {
		return "", homeDirectoryStamp{}, false
	}
	var names []string
	manual := map[string]bool{}
	for _, row := range pp {
		if row == nil {
			return "", homeDirectoryStamp{}, false
		}
		grp, ok := row.Adapter().(outboundgroup.ProxyGroup)
		if !ok || grp.Hidden() {
			continue
		}
		if row.Name() != grp.Name() || strictHomeRoot(s, row.Name()) != row {
			return "", homeDirectoryStamp{}, false
		}
		isManual := row.Type() == C.Selector
		if isManual {
			manual[row.Name()] = true
		}
		if !exclude || isManual {
			names = append(names, row.Name())
		}
	}
	dir := homeDirectoryStamp{root, p, v}
	if !homeDirectoryCurrent(s, mode, dir) {
		return "", homeDirectoryStamp{}, false
	}
	return homeRuleGroup(names, manual, saved), dir, true
}
func homeDirectoryCurrent(s HomeCatalogueScope, mode MT.TunnelMode, d homeDirectoryStamp) bool {
	if MT.Mode() != mode {
		return false
	}
	if mode == MT.Global {
		return d == (homeDirectoryStamp{})
	}
	if mode != MT.Rule || d.root == nil || d.provider == nil || strictHomeRoot(s, "GLOBAL") != d.root || !strictHomeProvider(s, d.provider) {
		return false
	}
	g, ok := d.root.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		return false
	}
	pp := g.Providers()
	return len(pp) > 0 && len(pp) <= 128 && pp[0] == d.provider && d.provider.Version() == d.version
}
func homeCatalogueGeneration() uint64 {
	nodes.mu.Lock()
	defer nodes.mu.Unlock()
	return nodes.generation
}
func homeCatalogueStamp(s HomeCatalogueScope, group string, mode MT.TunnelMode, root C.Proxy) (homeProviderStamp, outboundgroup.ProxyGroup, bool) {
	if s.OwnerEpoch == 0 || s.ReadyGeneration == 0 || MT.Mode() != mode || root == nil || strictHomeRoot(s, group) != root {
		return homeProviderStamp{}, nil, false
	}
	v := homeProviderScope{profile: s.Profile, group: group, readyGeneration: s.ReadyGeneration, mode: mode, root: root, registered: MT.Providers(), controllerSafe: true}
	stamp, g, ok := observeProviderStamp(v)
	if !ok {
		return homeProviderStamp{}, nil, false
	}
	switch g.(type) {
	case *outboundgroup.Selector, *outboundgroup.URLTest, *outboundgroup.Fallback:
	default:
		return homeProviderStamp{}, nil, false
	}
	for _, row := range stamp.providers {
		if !strictHomeProvider(s, row.provider) {
			return homeProviderStamp{}, nil, false
		}
	}
	return stamp, g, true
}

// Internal proof; no user/Binder wire or caller-supplied live identities.
type HomeCatalogueProof struct {
	owner, ready, token, sequence, observation uint64
	profile, group                             string
	mode                                       MT.TunnelMode
}
type HomeCatalogueRead struct {
	Status    string // observed, unsupported, unavailable, busy
	Mode      MT.TunnelMode
	Node      *Proxy
	Available bool
	Token     uint64
	Names     []string // private in-process; nil if already known token
	Proof     HomeCatalogueProof
}
type HomeCatalogueCache struct {
	stamp                  *homeProviderStamp
	dir                    homeDirectoryStamp
	owner, token, sequence uint64
	available              bool
	names                  []string
	proof                  HomeCatalogueProof
}

// Called under profileLoadLock on every native load start/taint. Do not reset
// counters: same-service old proof/token must never collide after reload.
func (c *HomeCatalogueCache) Retire() {
	c.stamp = nil
	c.dir = homeDirectoryStamp{}
	c.owner = 0
	c.available = false
	c.names = nil
	c.proof = HomeCatalogueProof{}
}
func (c *HomeCatalogueCache) Read(s HomeCatalogueScope, exclude bool, saved string, knownToken uint64) HomeCatalogueRead {
	c.proof = HomeCatalogueProof{}
	if c.sequence == ^uint64(0) {
		c.Retire()
		return HomeCatalogueRead{Status: "unsupported"}
	}
	c.sequence++
	if s.OwnerEpoch == 0 || s.ReadyGeneration == 0 || s.Profile == "" {
		c.Retire()
		return HomeCatalogueRead{Status: "unavailable"}
	}
	mode := MT.Mode()
	if mode != MT.Rule && mode != MT.Global {
		c.Retire()
		return HomeCatalogueRead{Status: "observed", Mode: mode}
	}
	group, dir, ok := homeCatalogueGroup(s, mode, exclude, saved)
	if !ok {
		c.Retire()
		return HomeCatalogueRead{Status: "unsupported"}
	}
	result := HomeCatalogueRead{Status: "observed", Mode: mode}
	if group == "" {
		c.Retire()
		return result
	}
	root := strictHomeRoot(s, group)
	if root == nil {
		c.Retire()
		return HomeCatalogueRead{Status: "unavailable"}
	}
	generation := homeCatalogueGeneration()
	before, g, stampOK := homeCatalogueStamp(s, group, mode, root)
	changed := stampOK && (c.stamp == nil || c.owner != s.OwnerEpoch || c.dir != dir || !c.stamp.equal(before))
	// Exactly old leaf formatting and two validations; observe only on change.
	row, observed := querySelectedHomeProxyObserved(group, mode, root, MT.Proxies, changed)
	result.Node = row
	if MT.Mode() != mode || strictHomeRoot(s, group) != root || !homeDirectoryCurrent(s, mode, dir) || homeCatalogueGeneration() != generation {
		c.Retire()
		return HomeCatalogueRead{Status: "unavailable"}
	}
	if result.Node == nil || generation == 0 || !stampOK {
		c.Retire()
		return result
	}
	after, _, ok := homeCatalogueStamp(s, group, mode, root)
	if !ok || !before.equal(after) {
		c.Retire()
		return result
	}
	if changed {
		var names []string
		available := false
		if members, ok := observed.snapshot(root); ok {
			names, available = projectObservedProviderNames(before, g, members)
		}
		// A changed root/mode/generation invalidates both; provider-only change
		// only invalidates catalogue. Never do another selected group read.
		if MT.Mode() != mode || strictHomeRoot(s, group) != root || !homeDirectoryCurrent(s, mode, dir) || homeCatalogueGeneration() != generation {
			c.Retire()
			return HomeCatalogueRead{Status: "unavailable"}
		}
		after, _, ok = homeCatalogueStamp(s, group, mode, root)
		if !ok || !before.equal(after) || c.token == ^uint64(0) {
			c.Retire()
			return result
		}
		c.token++
		c.owner = s.OwnerEpoch
		c.dir = dir
		c.stamp = &before
		c.available = available
		c.names = nil
		if available {
			c.names = append([]string{}, names...)
		}
	}
	if !c.available {
		return result
	}
	result.Available = true
	result.Token = c.token
	c.proof = HomeCatalogueProof{owner: s.OwnerEpoch, ready: s.ReadyGeneration, token: c.token, sequence: c.sequence, observation: generation, profile: s.Profile, group: group, mode: mode}
	result.Proof = c.proof
	if knownToken != c.token {
		result.Names = append([]string{}, c.names...)
	}
	return result
}

// After local classification, confirm only freshest proof and actual owner
// scope without rereading a group member list, provider.Proxies, or selecting.
func (c *HomeCatalogueCache) Confirm(s HomeCatalogueScope, p HomeCatalogueProof) bool {
	if p.sequence == 0 || p != c.proof || !c.available || c.stamp == nil || p.token != c.token {
		return false
	}
	if p.owner != s.OwnerEpoch || p.ready != s.ReadyGeneration || p.profile != s.Profile {
		c.proof = HomeCatalogueProof{}
		return false
	}
	for i := 0; i < 2; i++ {
		root := strictHomeRoot(s, p.group)
		stamp, _, ok := homeCatalogueStamp(s, p.group, p.mode, root)
		if !ok || homeCatalogueGeneration() != p.observation || !homeDirectoryCurrent(s, p.mode, c.dir) || !c.stamp.equal(stamp) {
			c.proof = HomeCatalogueProof{}
			return false
		}
	}
	c.proof = HomeCatalogueProof{}
	return true
}
