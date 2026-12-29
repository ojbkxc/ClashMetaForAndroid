package tunnel

import (
	"encoding/json"
	"sort"
	"strings"
	"time"

	"github.com/dlclark/regexp2"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	P "github.com/metacubex/mihomo/adapter/provider"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/log"
	"github.com/metacubex/mihomo/tunnel"
)

type SortMode int

const (
	Default SortMode = iota
	Title
	Delay
)

type Proxy struct {
	Name           string `json:"name"`
	Title          string `json:"title"`
	Subtitle       string `json:"subtitle"`
	Type           string `json:"type"`
	Delay          int    `json:"delay"`
	RouteFreshForMs int64 `json:"routeFreshForMs,omitempty"`
	RouteTestFailed bool `json:"routeTestFailed,omitempty"`
	NodeDelay      int    `json:"nodeDelay"`
	NodeTestID     string `json:"nodeTestId,omitempty"`
	NodeShareID    string `json:"nodeShareId,omitempty"`
	NodeTestState  string `json:"nodeTestState,omitempty"`
	NodeFreshForMs int64  `json:"nodeFreshForMs,omitempty"`
	NodeDelayKind  string `json:"nodeDelayKind,omitempty"`
	IsGroup        bool   `json:"isGroup"`
}

type ProxyGroup struct {
	Type                 string   `json:"type"`
	Now                  string   `json:"now"`
	Proxies              []*Proxy `json:"proxies"`
	RouteHealthAvailable bool     `json:"routeHealthAvailable"`
}

type sortableProxyList struct {
	list []*Proxy
	less func(a, b *Proxy) bool
}

func (s *sortableProxyList) Len() int {
	return len(s.list)
}

func (s *sortableProxyList) Less(i, j int) bool {
	return s.less(s.list[i], s.list[j])
}

func (s *sortableProxyList) Swap(i, j int) {
	s.list[i], s.list[j] = s.list[j], s.list[i]
}

func QueryProxyGroupNames(excludeNotSelectable bool) []string {
	mode := tunnel.Mode()

	if mode == tunnel.Direct {
		return []string{}
	}

	globalProxy := tunnel.Proxies()["GLOBAL"]
	if globalProxy == nil {
		return []string{}
	}
	global, ok := globalProxy.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		return []string{}
	}
	providers := global.Providers()
	if len(providers) == 0 || providers[0] == nil {
		return []string{}
	}
	proxies := providers[0].Proxies()
	result := make([]string, 0, len(proxies)+1)

	if mode == tunnel.Global {
		result = append(result, "GLOBAL")
	}

	for _, p := range proxies {
		if g, ok := p.Adapter().(outboundgroup.ProxyGroup); ok {
			if !excludeNotSelectable || p.Type() == C.Selector {
				if g.Hidden() {
					continue
				}
				result = append(result, p.Name())
			}
		}
	}

	return result
}

func QueryProxyGroup(name string, sortMode SortMode, uiSubtitlePattern *regexp2.Regexp) *ProxyGroup {
	return queryProxyGroup(tunnel.Proxies, name, sortMode, uiSubtitlePattern, time.Now)
}

func queryProxyGroup(read func() map[string]C.Proxy, name string, sortMode SortMode, uiSubtitlePattern *regexp2.Regexp, clock func() time.Time) *ProxyGroup {
	p := read()[name]

	if p == nil {
		log.Warnln("Query group `%s`: not found", name)

		return nil
	}

	g, ok := p.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		log.Warnln("Query group `%s`: invalid type %s", name, p.Type().String())

		return nil
	}

	testURL := groupDelayURL(g)
	// Hold the exact membership used to convert each row. A live provider
	// can replace same-name adapters without replacing the group object.
	members := g.Proxies()
	scope := nodes.scope(g.Providers())
	proxies := convertProxies(members, uiSubtitlePattern, testURL, clock, scope)

	switch sortMode {
	case Title:
		wrapper := &sortableProxyList{
			list: proxies,
			less: func(a, b *Proxy) bool {
				return strings.Compare(a.Title, b.Title) < 0
			},
		}

		sort.Sort(wrapper)
	case Delay:
		wrapper := &sortableProxyList{
			list: proxies,
			less: func(a, b *Proxy) bool {
				return lessDisplayLatency(a, b)
			},
		}

		sort.Stable(wrapper)
	case Default:
	default:
	}

	now := confirmedGroupSelection(g)
	// Profile/physical path/membership can change while formatting or
	// sorting. Compare instances in subscription order, not names or IDs;
	// a stale row must not become a selectable new same-name node.
	if !sameProxyMembers(members, g.Proxies()) || read()[name] != p || !nodes.nodeScopeCurrent(scope) {
		return nil
	}
	return &ProxyGroup{
		Type:                 g.Type().String(),
		Now:                  now,
		Proxies:              proxies,
		RouteHealthAvailable: testURL != "" && len(g.Providers()) > 0,
	}
}

func sameProxyMembers(before, after []C.Proxy) bool {
	if len(before) != len(after) {
		return false
	}
	for i := range before {
		if before[i] != after[i] {
			return false
		}
	}
	return true
}

// Sort the same measurements shown by the badge, without comparing direct
// RTT and HTTP website latency as if they were interchangeable measurements.
// Stable sorting retains subscription order for equal and unknown rows.
func displayLatencyRank(p *Proxy) (rank, ms int) {
	if p == nil || p.IsGroup {
		return 2, unknownDisplayDelay
	}
	switch p.Type {
	case "Direct", "Reject", "RejectDrop", "Compatible", "Pass", "PassRule", "Rematch", "Dns":
		return 2, unknownDisplayDelay
	}
	// A fast endpoint cannot establish that a website request succeeded.
	// Keep its RTT visible but out of the successful buckets while the
	// exact URL failure is fresh. This does not affect engine routing.
	if p.RouteTestFailed && p.Delay == unknownDisplayDelay && p.RouteFreshForMs > 0 {
		return 2, unknownDisplayDelay
	}
	if p.NodeTestState == "measured" && (p.NodeDelayKind == "tcp" || p.NodeDelayKind == "quic") &&
		p.NodeDelay > 0 && p.NodeDelay < unknownDisplayDelay && p.NodeFreshForMs > 0 {
		return 0, p.NodeDelay
	}
	if p.Delay > 0 && p.Delay < unknownDisplayDelay && p.RouteFreshForMs > 0 {
		return 1, p.Delay
	}
	return 2, unknownDisplayDelay
}

func lessDisplayLatency(a, b *Proxy) bool {
	ar, am := displayLatencyRank(a)
	br, bm := displayLatencyRank(b)
	return ar < br || ar == br && am < bm
}

// QueryProxyGroupSelections returns lightweight, aligned current-selection names
// only for real child groups of the exact requesting parent. Missing/ambiguous,
// empty, or superseded identities return an empty string, not a guessed node.
func QueryProxyGroupSelections(parent string, names []string) []string {
	mode := tunnel.Mode()
	result := queryProxyGroupSelections(tunnel.Proxies, parent, names)
	if tunnel.Mode() != mode {
		return make([]string, len(names))
	}
	return result
}

func queryProxyGroupSelections(read func() map[string]C.Proxy, parent string, names []string) []string {
	result := make([]string, len(names))
	current := read()
	parentProxy := current[parent]
	if parentProxy == nil {
		return result
	}
	parentGroup, ok := parentProxy.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		return result
	}
	// Read only requested members, then verify relationship again after
	// collecting child choices. A provider refresh may have replaced a
	// same-name group or removed it while leaving the parent object intact.
	members := requestedGroupMembers(parentGroup.Proxies(), names)
	selected := make([]C.Proxy, len(names))
	for index, name := range names {
		member := members[name].proxy
		if member == nil || member != current[name] {
			continue
		}
		group, ok := member.Adapter().(outboundgroup.ProxyGroup)
		if !ok {
			continue
		}
		selected[index] = confirmedGroupMember(group)
	}
	for index, name := range names {
		choice := selected[index]
		if choice == nil {
			continue
		}
		group := members[name].proxy.Adapter().(outboundgroup.ProxyGroup)
		if confirmedGroupMember(group) != choice {
			selected[index] = nil
		}
	}
	latestMembers := requestedGroupMembers(parentGroup.Proxies(), names)
	latest := read()
	if latest[parent] != parentProxy {
		return result
	}
	for index, name := range names {
		member := members[name].proxy
		choice := selected[index]
		if choice != nil && member == latest[name] && member == latestMembers[name].proxy {
			result[index] = choice.Name()
		}
	}

	if read()[parent] != parentProxy {
		return make([]string, len(names))
	}
	return result
}

type requestedGroupMember struct {
	proxy C.Proxy
	seen  bool
}

// Reserve membership state only for requested names, but inspect the whole
// group so duplicates (including group/leaf collisions) remain ambiguous.
func requestedGroupMembers(proxies []C.Proxy, names []string) map[string]requestedGroupMember {
	members := make(map[string]requestedGroupMember, len(names))
	for _, name := range names {
		if name != "" {
			members[name] = requestedGroupMember{}
		}
	}
	for _, member := range proxies {
		if member == nil {
			continue
		}
		name := member.Name()
		match, requested := members[name]
		if !requested {
			continue
		}
		if match.seen {
			members[name] = requestedGroupMember{seen: true}
		} else {
			members[name] = requestedGroupMember{proxy: member, seen: true}
		}
	}
	return members
}

func confirmedGroupSelection(group outboundgroup.ProxyGroup) string {
	if member := confirmedGroupMember(group); member != nil {
		return member.Name()
	}
	return ""
}

// URLTest caches the chosen proxy instance for up to 10 seconds. After a
// provider replaces a leaf under the same name, Now() alone would silently
// bind the old choice to the new leaf's history. Verify the actual unwrapped
// instance is the unique current member, not merely a matching name.
func confirmedGroupMember(group outboundgroup.ProxyGroup) C.Proxy {
	return confirmedGroupMemberObserved(group, nil)
}

// An optional observer sees only the exact membership that the existing
// choice verification already acquired. Never read the group again for it.
func confirmedGroupMemberObserved(group outboundgroup.ProxyGroup, observe func([]C.Proxy)) C.Proxy {
	switch group.Type() {
	case C.Selector, C.URLTest, C.Fallback:
	default:
		return nil
	}
	selected := group.Unwrap(nil, false)
	if selected == nil {
		return nil
	}
	members := group.Proxies()
	if exactHomeMember(members, selected.Name()) != selected ||
		group.Unwrap(nil, false) != selected {
		return nil
	}
	if observe != nil {
		observe(members)
	}
	return selected
}

// Optional display-only root observation; scope, provider versions and
// generation must still be verified by the future owner before publishing.
// This is not a route selection or live provider receipt.
type homeRootMembership struct {
	root                C.Proxy
	members             []C.Proxy
	confirmed, rejected bool
}

const maxObservedHomeMembers = 4096

func (o *homeRootMembership) reject() {
	o.members = nil
	o.confirmed = false
	o.rejected = true
}

func (o *homeRootMembership) record(members []C.Proxy) {
	if o.rejected {
		return
	}
	if len(members) == 0 || len(members) > maxObservedHomeMembers {
		o.reject()
		return
	}
	for _, member := range members {
		if member == nil {
			o.reject()
			return
		}
	}
	if o.members == nil {
		o.members = append([]C.Proxy(nil), members...)
	} else if !sameProxyMembers(o.members, members) {
		o.reject()
	}
}

func (o *homeRootMembership) snapshot(expectedRoot C.Proxy) ([]C.Proxy, bool) {
	if o == nil || expectedRoot == nil || o.root != expectedRoot || !o.confirmed || o.rejected {
		return nil, false
	}
	return append([]C.Proxy(nil), o.members...), true
}

// QuerySelectedHomeProxy reads one exact selected leaf, never a universal route
// in rule mode. The caller passes the same visible group as the proxy screen.
func QuerySelectedHomeProxy(groupName string) *Proxy {
	mode := tunnel.Mode()
	if (mode != tunnel.Rule && mode != tunnel.Global) || (mode == tunnel.Global) != (groupName == "GLOBAL") {
		return nil
	}
	read := tunnel.Proxies
	root := read()[groupName]
	if root == nil {
		return nil
	}
	row, _ := querySelectedHomeProxyObserved(groupName, mode, root, read, false)
	return row
}

// The existing formatting/validation sequence, optionally piggybacking B.
// No new group/member read: projection may only consume the observation.
func querySelectedHomeProxyObserved(groupName string, mode tunnel.TunnelMode, root C.Proxy, read func() map[string]C.Proxy, observe bool) (*Proxy, *homeRootMembership) {
	selected, group, valid, observed := selectedHomeLeafObserved(root, read, observe)
	if selected == nil || !valid() {
		return nil, nil
	}
	scope := nodes.scopeForMember(group.Providers(), selected)
	rows := convertProxies([]C.Proxy{selected}, nil, "", time.Now, scope)
	if len(rows) != 1 || tunnel.Mode() != mode || read()[groupName] != root || !valid() || !nodes.nodeScopeCurrent(scope) {
		return nil, nil
	}
	return rows[0], observed
}

// A selector, URLTest or fallback has a single current choice. Follow exact
// group memberships to a leaf; never guess for load balancing, cycles, relay,
// or concurrent profile replacement. Readback must still match after formatting.
func selectedHomeLeaf(root C.Proxy, read func() map[string]C.Proxy) (C.Proxy, outboundgroup.ProxyGroup, func() bool) {
	leaf, group, valid, _ := selectedHomeLeafObserved(root, read, false)
	return leaf, group, valid
}

// The existing registered route read keeps a nil observation. The internal
// catalogue candidate can opt in without changing selection or validation.
func selectedHomeLeafObserved(root C.Proxy, read func() map[string]C.Proxy, observe bool) (C.Proxy, outboundgroup.ProxyGroup, func() bool, *homeRootMembership) {
	var observation *homeRootMembership
	if observe {
		observation = &homeRootMembership{root: root}
	}
	type edge struct {
		group outboundgroup.ProxyGroup
		child C.Proxy
	}
	var chain []edge
	current := root
	seen := make(map[string]bool)
	for len(chain) < 32 && current != nil {
		if seen[current.Name()] || read()[current.Name()] != current {
			break
		}
		seen[current.Name()] = true
		group, ok := current.Adapter().(outboundgroup.ProxyGroup)
		if !ok {
			break
		}
		switch group.Type() {
		case C.Selector, C.URLTest, C.Fallback:
		default:
			if observation != nil {
				observation.reject()
			}
			return nil, nil, func() bool { return false }, observation
		}
		var record func([]C.Proxy)
		if observation != nil && len(chain) == 0 {
			record = observation.record
		}
		next := confirmedGroupMemberObserved(group, record)
		if next == nil {
			break
		}
		chain = append(chain, edge{group, next})
		if _, isGroup := next.Adapter().(outboundgroup.ProxyGroup); !isGroup {
			// Dynamic provider leaf nodes need not appear in the root map.
			return next, group, func() (valid bool) {
				if observation != nil {
					observation.confirmed = false
					defer func() {
						if !valid {
							observation.reject()
							return
						}
						observation.confirmed = !observation.rejected && observation.members != nil
					}()
				}
				if read()[root.Name()] != root {
					return false
				}
				for i, e := range chain {
					var record func([]C.Proxy)
					if observation != nil && i == 0 {
						record = observation.record
					}
					if confirmedGroupMemberObserved(e.group, record) != e.child {
						return false
					}
					if _, isGroup := e.child.Adapter().(outboundgroup.ProxyGroup); isGroup && read()[e.child.Name()] != e.child {
						return false
					}
				}
				return true
			}, observation
		}
		current = next
	}
	if observation != nil {
		observation.reject()
	}
	return nil, nil, func() bool { return false }, observation
}

func exactHomeMember(members []C.Proxy, name string) C.Proxy {
	if name == "" {
		return nil
	}
	var matched C.Proxy
	for _, p := range members {
		if p == nil || p.Name() != name {
			continue
		}
		if matched != nil {
			return nil
		}
		matched = p
	}
	return matched
}

func exactSelectedLeaf(members []C.Proxy, name string) C.Proxy {
	if name == "" {
		return nil
	}
	var matched C.Proxy
	for _, p := range members {
		if p == nil || p.Name() != name {
			continue
		}
		if matched != nil {
			return nil
		}
		if _, isGroup := p.Adapter().(outboundgroup.ProxyGroup); isGroup {
			return nil
		}
		switch p.Type() {
		case C.Direct, C.Reject, C.RejectDrop, C.Compatible, C.Pass, C.PassRule, C.Rematch, C.Dns:
			return nil
		}
		matched = p
	}
	return matched
}

func PatchSelector(selector, name string) bool {
	p := tunnel.Proxies()[selector]

	if p == nil {
		log.Warnln("Patch selector `%s`: not found", selector)

		return false
	}

	g, ok := p.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		log.Warnln("Patch selector `%s`: invalid type %s", selector, p.Type().String())

		return false
	}

	s, ok := g.(outboundgroup.SelectAble)
	if !ok {
		log.Warnln("Patch selector `%s`: invalid type %s", selector, p.Type().String())

		return false
	}

	// Selector, URLTest and Fallback unwrap without touching provider activity.
	// Compare actual member instances, not just names (providers may replace
	// same-name nodes). Same-effective choices still validate and persist but
	// do not disconnect traffic.
	before := g.Unwrap(nil, false)
	return applyManualSelection(selector, name, s.Set, prepareConnCloseByGroup, func() bool {
		after := g.Unwrap(nil, false)
		return before != after
	})
}

// Stale rows are common when a provider refreshes. A rejected choice must
// leave existing connections and the saved selection untouched.
func applyManualSelection(selector, name string, set func(string) error, prepareClose func(string) func(), changed func() bool) bool {
	closePrevious := prepareClose(selector)
	if err := set(name); err != nil {
		log.Warnln("Patch selector `%s`: %s", selector, err.Error())
		return false
	}

	log.Infoln("Patch selector %s -> %s", selector, name)

	if changed() && closePrevious != nil {
		closePrevious()
	}

	return true
}

// The public group metadata exposes its effective URL after provider inheritance.
// Do not guess it from the child proxy: one proxy can be tested against several
// URLs by different groups with very different latency.
func groupDelayURL(g outboundgroup.ProxyGroup) string {
	raw, err := g.MarshalJSON()
	if err != nil {
		return ""
	}
	var metadata struct {
		TestURL *string `json:"testUrl"`
	}
	if json.Unmarshal(raw, &metadata) != nil || metadata.TestURL == nil {
		return ""
	}
	if *metadata.TestURL != "" || g.Type() != C.Selector {
		return *metadata.TestURL
	}
	// Selectors suppress the dashboard testUrl when it is Mihomo's default.
	// Its synthetic GLOBAL selector, however, has no configured test URL.
	pds := g.Providers()
	if g.Name() == "GLOBAL" && len(pds) == 1 && pds[0].Name() == P.ReservedName {
		return ""
	}
	return C.DefaultTestURL
}

const unknownDisplayDelay = 0xffff

// This is a recent device-side HTTP measurement, not an ICMP ping. An old
// sample (e.g. after returning to the app) is not a current measurement.
const displayDelayMaxAge = 15 * time.Minute

func displayDelay(histories map[string]C.ProxyState, url string, now time.Time) int {
	ms, _ := routeDelayReading(histories, url, now, time.Time{})
	return ms
}

// Route measurements come from exact URLTest history. They are independent
// of direct endpoint RTT, and expire independently. Never reuse another URL's
// history or treat unsuccessful/zero/unknown values as latency.
func routeDelayReading(histories map[string]C.ProxyState, url string, now, pathSince time.Time) (int, int64) {
	ms, ttl, failed := routeTestReading(histories, url, now, pathSince)
	if failed {
		return unknownDisplayDelay, 0
	}
	return ms, ttl
}

// Mihomo records an unsuccessful URL test as Alive=false and Delay=0. Keep
// that evidence separate from missing or expired measurements; a website test
// failure is not proof that the entire node is offline.
func routeTestReading(histories map[string]C.ProxyState, url string, now, pathSince time.Time) (int, int64, bool) {
	state := histories[url]
	if url == "" || len(state.History) == 0 {
		return unknownDisplayDelay, 0, false
	}
	last := state.History[len(state.History)-1]
	// The upstream URLTest writes Alive and enqueues its history separately.
	// Concurrent automatic/manual checks can publish out of completion-time
	// order. A late append of an older success must not hide a newer failure
	// (or vice versa); the Alive bit is not attributable in this snapshot.
	for _, previous := range state.History[:len(state.History)-1] {
		if previous.Time.After(last.Time) || (previous.Time.Equal(last.Time) && previous.Delay != last.Delay) {
			return unknownDisplayDelay, 0, false
		}
	}
	age := now.Sub(last.Time)
	if last.Time.IsZero() || last.Time.Before(pathSince) || age < 0 || age >= displayDelayMaxAge {
		return unknownDisplayDelay, 0, false
	}
	remaining := (displayDelayMaxAge - age + time.Millisecond - 1).Milliseconds()
	if !state.Alive && last.Delay == 0 {
		return unknownDisplayDelay, remaining, true
	}
	if !state.Alive || last.Delay == 0 || last.Delay >= unknownDisplayDelay {
		return unknownDisplayDelay, 0, false
	}
	return int(last.Delay), remaining, false
}

func convertProxies(proxies []C.Proxy, uiSubtitlePattern *regexp2.Regexp, testURL string, clock func() time.Time, scope nodeScope) []*Proxy {
	result := make([]*Proxy, 0, len(proxies))
	// One verified physical path read per group, not per node or under the
	// batch mutex. Sockets and results are checked separately at probe time.
	ready := nodeProtectionReady()
	showRouteHistory := testURL != "" && nodes.routeHistoryCurrent(scope)

	for _, p := range proxies {
		name := p.Name()
		title := name
		subtitle := p.Type().String()

		if uiSubtitlePattern != nil {
			if _, ok := p.Adapter().(outboundgroup.ProxyGroup); !ok {
				runes := []rune(name)
				match, err := uiSubtitlePattern.FindRunesMatch(runes)
				if err == nil && match != nil {
					title = string(runes[:match.Index]) + string(runes[match.Index+match.Length:])
					subtitle = string(runes[match.Index : match.Index+match.Length])
				}
			}
		}
		delay, routeTTL, routeFailed := unknownDisplayDelay, int64(0), false
		var histories map[string]C.ProxyState
		if showRouteHistory {
			histories = p.ExtraDelayHistories()
		}
		// Observe time after fetching the row's history. A result that
		// completed while group conversion was in progress is not a
		// future-dated sample just because an earlier row was read first.
		now := clock()
		if showRouteHistory {
			delay, routeTTL, routeFailed = routeTestReading(histories, testURL, now, scope.pathSince)
		}

		_, isGroup := p.Adapter().(outboundgroup.ProxyGroup)

		nodeDelay, kind, state, remaining := nodes.stateWithProtection(p, now, scope, ready)
		id := ""
		if state == "pending" || state == "measured" || state == "failed" {
			id = nodeID(p)
		}
		shareID := ""
		if !isGroup && p.ProxyInfo().ProviderName == "" {
			switch p.Type() {
			case C.Hysteria2, C.AnyTLS, C.Vless:
				shareID = nodeID(p)
			}
		}
		result = append(result, &Proxy{
			NodeShareID: shareID,
			Name:          name,
			Title:         strings.TrimSpace(title),
			Subtitle:      strings.TrimSpace(subtitle),
			Type:          p.Type().String(),
			Delay:         delay,
			RouteFreshForMs: routeTTL,
			RouteTestFailed: routeFailed,
			NodeDelay:     nodeDelay,
			NodeDelayKind: kind, NodeTestID: id, NodeTestState: state, NodeFreshForMs: remaining,
			IsGroup: isGroup,
		})
	}
	// Expiry cutoff may have advanced while a large group was converted.
	if showRouteHistory && !nodes.routeHistoryCurrent(scope) {
		for _, p := range result {
			p.Delay = unknownDisplayDelay
			p.RouteFreshForMs = 0
			p.RouteTestFailed = false
		}
	}
	// convertProxies also serves the single selected-home readback. Do not
	// retain an earlier row's direct receipt or test ID if the generation
	// was invalidated while a later row was formatted.
	if !nodes.nodeScopeCurrent(scope) {
		for _, p := range result {
			p.NodeDelay = unknownDisplayDelay
			p.NodeDelayKind = ""
			p.NodeTestID = ""
			p.NodeTestState = "unavailable"
			p.NodeFreshForMs = 0
		}
	}
	return result
}
