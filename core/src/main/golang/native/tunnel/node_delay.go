package tunnel

import (
	"context"
	"encoding/json"
	"errors"
	"net"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"cfa/native/app"
	"cfa/native/common"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	impl "github.com/metacubex/mihomo/adapter/provider"
	"github.com/metacubex/mihomo/component/dialer"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
	MT "github.com/metacubex/mihomo/tunnel"
)

// These results never enter Mihomo's health history or change proxy selection.
const (
	nodeWorkers        = common.ProbeWorkers
	nodeBatchLimit     = 32
	nodeBatchTimeout   = 12 * time.Second
	nodeConnectTimeout = 3 * time.Second
	nodeRepeatInterval = 5 * time.Second
)

type nodeTarget struct {
	kind       string
	provider   P.ProxyProvider // exact parsed provider, only for dynamic rows
	version    uint32
	serverName string // only for verified, single-port QUIC; never credentials
}

type nodeReading struct {
	at     time.Time
	ms     int
	target nodeTarget
}

type nodeBatch struct {
	mu         sync.Mutex
	cancel     context.CancelFunc
	generation uint64
	pathSince  time.Time
	// Counts manually dispatched health checks by generation. Upstream URLTest
	// assigns timestamps when a request finishes, not when it starts.
	routeHealthRuns map[uint64]int
	// Only exact instances from the active parsed profile, not names or addresses.
	providers map[string]P.ProxyProvider
	eligible  map[C.Proxy]nodeTarget
	samples   map[C.Proxy]nodeReading
}

var nodes nodeBatch
var nodeRun = make(chan struct{}, 1)

func ConfigureNodeMeasurements(raw []map[string]any, parsed map[string]C.Proxy, providers map[string]P.ProxyProvider, sources map[string]map[string]any) {
	eligible := make(map[C.Proxy]nodeTarget)
	for _, row := range raw {
		name, _ := row["name"].(string)
		p := parsed[name]
		if p != nil {
			if target, ok := directNodeTarget(row, p); ok {
				eligible[p] = target
			}
		}
	}
	for name, source := range sources {
		if pd, ok := providers[name].(*impl.InlineProvider); ok && pd.Name() == name {
			recordInlineTargets(eligible, source, pd)
		}
	}
	nodes.mu.Lock()
	defer nodes.mu.Unlock()
	nodes.invalidate()
	nodes.eligible = eligible
	nodes.providers = make(map[string]P.ProxyProvider, len(providers))
	for name, p := range providers {
		nodes.providers[name] = p
	}
}

// Inline providers can prove VLESS transport / Hysteria TLS options from the
// local profile. Only the exact immutable, untransformed 1:1 payload qualifies.
// Retain no source records, credentials or URLs, only the necessary QUIC TLS name.
func recordInlineTargets(out map[C.Proxy]nodeTarget, source map[string]any, pd *impl.InlineProvider) {
	if typ, ok := source["type"].(string); !ok || typ != "inline" {
		return
	}
	for key := range source {
		switch key {
		case "type", "payload", "health-check":
		default:
			return
		}
	}
	var rows []map[string]any
	switch v := source["payload"].(type) {
	case []map[string]any:
		rows = v
	case []any:
		for _, elem := range v {
			row, ok := elem.(map[string]any)
			if !ok {
				return
			}
			rows = append(rows, row)
		}
	default:
		return
	}
	ver := pd.Version()
	members := pd.Proxies()
	if len(members) != len(rows) {
		return
	}
	// The pinned parser preserves order and deduplicates names; reject any
	// mismatch instead of trying to match duplicate or transformed display names.
	for i, row := range rows {
		name, ok := row["name"].(string)
		if !ok || members[i].Name() != name || members[i].ProxyInfo().ProviderName != pd.Name() {
			return
		}
	}
	for i, row := range rows {
		p := members[i]
		host, ok := row["server"].(string)
		if !ok || host == "" {
			continue
		}
		var port string
		switch n := row["port"].(type) {
		case int:
			port = strconv.Itoa(n)
		case uint64:
			port = strconv.FormatUint(n, 10)
		case string:
			port = n
		default:
			continue
		}
		if net.JoinHostPort(host, port) != p.Addr() {
			continue
		}
		if t, ok := directNodeTarget(row, p); ok {
			t.provider = pd
			t.version = ver
			out[p] = t
		}
	}
}

// A manual provider check may already be dispatched when Android changes
// network or profile. Its old-path results can arrive with a new timestamp.
// Suppress only display of that history until all old-generation checks finish,
// then move the view cutoff beyond their completions. Never mutate upstream
// health or automatic routing state. Upstream autonomous health checks do not
// expose start-generation metadata and remain subject to history freshness.
func (b *nodeBatch) beginRouteHealth() uint64 {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.routeHealthRuns == nil {
		b.routeHealthRuns = make(map[uint64]int)
	}
	b.routeHealthRuns[b.generation]++
	return b.generation
}

func (b *nodeBatch) finishRouteHealth(gen uint64, now time.Time) {
	b.mu.Lock()
	defer b.mu.Unlock()
	n := b.routeHealthRuns[gen]
	if n == 0 {
		return
	}
	if n == 1 {
		delete(b.routeHealthRuns, gen)
	} else {
		b.routeHealthRuns[gen]--
	}
	if cutoff := now.Add(time.Nanosecond); gen != b.generation && cutoff.After(b.pathSince) {
		b.pathSince = cutoff
	}
}

func (b *nodeBatch) nodeScopeCurrent(sc nodeScope) bool {
	b.mu.Lock()
	defer b.mu.Unlock()
	return sc.gen == b.generation
}

func (b *nodeBatch) routeHistoryCurrent(sc nodeScope) bool {
	b.mu.Lock()
	defer b.mu.Unlock()
	if sc.gen != b.generation || !sc.pathSince.Equal(b.pathSince) {
		return false
	}
	for gen, count := range b.routeHealthRuns {
		if gen != b.generation && count > 0 {
			return false
		}
	}
	return true
}

// Active dialers may be rebound by Android when the underlying network changes.
func InvalidateNodeDelays() {
	nodes.mu.Lock()
	defer nodes.mu.Unlock()
	// URLTest history belongs to Mihomo. Preserve it for routing, but
	// never display a result recorded before the current probe path.
	nodes.pathSince = time.Now()
	nodes.invalidate()
}

func (b *nodeBatch) invalidate() {
	b.generation++
	if b.cancel != nil {
		b.cancel()
		b.cancel = nil
	}
	b.samples = make(map[C.Proxy]nodeReading)
}

// Static mappings are retained by identity only. Remote provider overrides and
// transports without an authoritative direct endpoint cannot be guessed.
func directNodeTarget(row map[string]any, p C.Proxy) (nodeTarget, bool) {
	info := p.ProxyInfo()
	if info.DialerProxy != "" || info.Interface != "" || info.RoutingMark != 0 || info.SMUX {
		return nodeTarget{}, false
	}
	typ, _ := row["type"].(string)
	host, port, err := net.SplitHostPort(p.Addr())
	n, errPort := strconv.ParseUint(port, 10, 16)
	_, ok := p.Adapter().(interface{ DialOptions() []dialer.Option })
	if err != nil || host == "" || errPort != nil || n == 0 || !ok {
		return nodeTarget{}, false
	}
	switch {
	case typ == "hysteria2" && p.Type() == C.Hysteria2:
		return directQUICProfile(row, host)
	case typ == "anytls" && p.Type() == C.AnyTLS:
	case typ == "trojan" && p.Type() == C.Trojan:
		// The pinned Trojan adapter dials TCP for every implemented
		// transport (raw TLS, WebSocket, and gRPC). Probe only its TCP
		// endpoint; do not send a TLS handshake or credentials.
	case typ == "vless" && p.Type() == C.Vless:
		network := ""
		for k, v := range row {
			if !strings.EqualFold(k, "network") {
				continue
			}
			// Reject noncanonical aliases and weak coercions rather than
			// misreading an XHTTP/QUIC profile as the default TCP.
			s, ok := v.(string)
			if k != "network" || !ok {
				return nodeTarget{}, false
			}
			network = s
		}
		switch network {
		case "", "tcp", "ws", "http", "h2", "grpc":
		default:
			return nodeTarget{}, false
		}
	default:
		return nodeTarget{}, false
	}
	return nodeTarget{kind: "tcp"}, true
}

// A provider may replace a node with another using the same name and address.
func (t nodeTarget) current() bool {
	return t.provider == nil || t.version == t.provider.Version()
}

type nodeScope struct {
	gen       uint64
	pathSince time.Time
	targets   map[C.Proxy]nodeTarget
}

// Only trust exact members of the current configured provider, after provider
// overrides. In the pinned upstream AnyTLS and Trojan prove TCP from type
// alone; VLESS transport and Hysteria2 TLS/obfuscation aren't exposed here.
func providerNodeTarget(pd P.ProxyProvider, p C.Proxy, version uint32) (nodeTarget, bool) {
	if p == nil || p.ProxyInfo().ProviderName != pd.Name() {
		return nodeTarget{}, false
	}
	var typ string
	switch p.Type() {
	case C.AnyTLS:
		typ = "anytls"
	case C.Trojan:
		typ = "trojan"
	default:
		return nodeTarget{}, false
	}
	t, ok := directNodeTarget(map[string]any{"type": typ}, p)
	if ok {
		t.provider = pd
		t.version = version
	}
	return t, ok
}

func (b *nodeBatch) scope(providers []P.ProxyProvider) nodeScope {
	b.mu.Lock()
	active, gen, since := b.providers, b.generation, b.pathSince
	b.mu.Unlock()
	scope := nodeScope{gen: gen, pathSince: since, targets: map[C.Proxy]nodeTarget{}}
	for _, pd := range providers {
		switch pd.(type) {
		case *impl.InlineProvider, *impl.ProxySetProvider:
		default:
			continue
		}
		if active[pd.Name()] != pd {
			continue
		}
		ver := pd.Version()
		for _, p := range pd.Proxies() {
			if t, ok := providerNodeTarget(pd, p, ver); ok {
				scope.targets[p] = t
			}
		}
	}
	return scope
}

// The periodic home readback needs a single selected leaf. Avoid rebuilding
// eligibility for every node of every provider (including unrelated providers).
// Keep the same exact instance, provider version and network generation guards;
// a provider name alone never authorizes a dynamic node.
func (b *nodeBatch) scopeForMember(providers []P.ProxyProvider, selected C.Proxy) nodeScope {
	b.mu.Lock()
	active, gen, since := b.providers, b.generation, b.pathSince
	b.mu.Unlock()
	scope := nodeScope{gen: gen, pathSince: since}
	// Static nodes and inline transports with authoritative local metadata are
	// already handled by eligibleTarget, independent of this dynamic scope.
	if selected == nil || (selected.Type() != C.AnyTLS && selected.Type() != C.Trojan) {
		return scope
	}
	name := selected.ProxyInfo().ProviderName
	if name == "" || active[name] == nil {
		return scope
	}
	for _, pd := range providers {
		switch pd.(type) {
		case *impl.InlineProvider, *impl.ProxySetProvider:
		default:
			continue
		}
		if pd != active[name] {
			continue
		}
		ver := pd.Version()
		for _, p := range pd.Proxies() {
			if p != selected {
				continue
			}
			if t, ok := providerNodeTarget(pd, p, ver); ok {
				scope.targets = map[C.Proxy]nodeTarget{p: t}
			}
			return scope
		}
	}
	return scope
}

func (b *nodeBatch) eligibleTarget(p C.Proxy, sc nodeScope) nodeTarget {
	if b.generation != sc.gen {
		return nodeTarget{}
	}
	if t := b.eligible[p]; t.kind != "" && t.current() {
		return t
	}
	if t := sc.targets[p]; t.current() {
		return t
	}
	return nodeTarget{}
}

// A missing protected physical path is a runtime condition, not an unsupported protocol.
func nodeProtectionReady() bool {
	if runtime.GOOS != "android" {
		return true
	}
	current, _ := app.ActiveNodeProbePath()
	return current != nil && current()
}

func (b *nodeBatch) target(p C.Proxy, sc nodeScope) nodeTarget {
	if runtime.GOOS == "android" {
		current, _ := app.ActiveNodeProbePath()
		if current == nil {
			return nodeTarget{}
		}
	}
	return b.eligibleTarget(p, sc)
}

func nodeID(p C.Proxy) string {
	// Pinned concrete outbound adapters expose Base.Id(), the same UUID
	// written in Base.MarshalJSON. Avoid repeated JSON allocation for rows.
	if adapter, ok := p.Adapter().(interface{ Id() string }); ok {
		id := adapter.Id()
		if len(id) == 36 {
			return id
		}
		return ""
	}
	// Keep the prior serialization contract for adapters without Id().
	raw, err := p.Adapter().MarshalJSON()
	var v struct {
		ID string `json:"id"`
	}
	if err != nil || json.Unmarshal(raw, &v) != nil || len(v.ID) != 36 {
		return ""
	}
	return v.ID
}

func (b *nodeBatch) state(p C.Proxy, now time.Time, sc nodeScope) (int, string, string, int64) {
	return b.stateWithProtection(p, now, sc, nodeProtectionReady())
}

func (b *nodeBatch) stateWithProtection(p C.Proxy, now time.Time, sc nodeScope, ready bool) (int, string, string, int64) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.generation != sc.gen {
		return unknownDisplayDelay, "", "unavailable", 0
	}
	target := b.eligibleTarget(p, sc)
	if target.kind == "" {
		return unknownDisplayDelay, "", "unsupported", 0
	}
	if !ready {
		return unknownDisplayDelay, "", "unavailable", 0
	}
	r := b.samples[p]
	age := now.Sub(r.at)
	if r.at.IsZero() || !r.target.current() || r.target.provider != target.provider || r.target.version != target.version || age < 0 || age >= displayDelayMaxAge {
		return unknownDisplayDelay, "", "pending", 0
	}
	remaining := (displayDelayMaxAge - age).Milliseconds() + 1
	if r.ms <= 0 || r.ms >= unknownDisplayDelay {
		return unknownDisplayDelay, "", "failed", remaining
	}
	return r.ms, target.kind, "measured", remaining
}

// Group and single requests re-resolve only current members. A stale ID cannot
// select a different same-name node. Querying coverage never probes the network.
func MeasureNodeDelays(name, id string) error {
	group := MT.Proxies()[name]
	if group == nil || group.Type() == C.Relay {
		return errNodeUnavailable
	}
	g, ok := group.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		return errNodeUnavailable
	}
	sc := nodes.scope(g.Providers())
	list := g.Proxies()
	return nodes.measureMembers(list, sc, id, measureNode)
}

func (b *nodeBatch) measureMembers(list []C.Proxy, sc nodeScope, id string, probe func(context.Context, C.Proxy, nodeTarget) int) error {
	if id != "" {
		if len(id) != 36 {
			return errNodeUnavailable
		}
		var match C.Proxy
		for _, p := range list {
			b.mu.Lock()
			t := b.target(p, sc)
			b.mu.Unlock()
			if t.kind != "" && nodeID(p) == id {
				if match != nil && match != p {
					return errNodeUnavailable
				}
				match = p
			}
		}
		if match == nil {
			return errNodeUnavailable
		}
		list = []C.Proxy{match}
	} else {
		list = batchProbeMembers(list)
	}
	return b.runScoped(list, sc, probe)
}

// Keep manual selection and single-ID tests intact. In a mixed group, a
// quota/expiry alias should not open another socket or take a bounded slot.
// Never edit the group-owned slice or remove the only remote choices.
func batchProbeMembers(list []C.Proxy) []C.Proxy {
	var filtered []C.Proxy
	hasNode := false
	for i, p := range list {
		switch p.Type() {
		case C.Direct, C.Reject, C.RejectDrop, C.Compatible, C.Pass, C.PassRule, C.Rematch, C.Dns,
			C.Relay, C.Selector, C.Fallback, C.URLTest, C.LoadBalance:
			// These do not count as remote nodes.
		default:
			if common.IsSubscriptionHint(p.Name()) {
				if filtered == nil {
					filtered = make([]C.Proxy, 0, len(list)-1)
					filtered = append(filtered, list[:i]...)
				}
				continue
			}
			hasNode = true
		}
		if filtered != nil {
			filtered = append(filtered, p)
		}
	}
	if hasNode && filtered != nil {
		return filtered
	}
	return list
}

var errNodeUnavailable = errors.New("node_changed")
var errNodeBusy = errors.New("node_batch_busy")
var errNodeRecent = errors.New("node_test_recent")

func (b *nodeBatch) runScoped(candidates []C.Proxy, sc nodeScope, probe func(context.Context, C.Proxy, nodeTarget) int) error {
	return b.runDirect(candidates, sc, probe, nil)
}

func (b *nodeBatch) runDirect(candidates []C.Proxy, sc nodeScope, probe func(context.Context, C.Proxy, nodeTarget) int, combined *combinedCheck) (resultErr error) {
	started := time.Now()
	diagnostic := &probeDiagnosticBatch{batchID: adapter.NewDiagnosticID()}
	eligibleCount, plannedCount := 0, 0
	defer func() { diagnostic.log(started, len(candidates), eligibleCount, plannedCount, resultErr) }()
	// Validate once outside the batch lock; actual probe sockets check again.
	if !nodeProtectionReady() {
		return errNodeUnavailable
	}
	select {
	case nodeRun <- struct{}{}:
	default:
		return errNodeBusy
	}
	defer func() { <-nodeRun }()
	b.mu.Lock()
	if sc.gen != b.generation {
		b.mu.Unlock()
		return errNodeUnavailable
	}
	ctx, cancel := context.WithTimeout(context.Background(), nodeBatchTimeout)
	b.cancel = cancel
	gen := b.generation
	now := time.Now()
	for p, r := range b.samples {
		if !r.target.current() || now.Sub(r.at) >= displayDelayMaxAge {
			delete(b.samples, p)
		}
	}
	list := make([]C.Proxy, 0, len(candidates))
	targets := make(map[C.Proxy]nodeTarget)
	for _, p := range candidates {
		if target := b.target(p, sc); target.kind != "" && targets[p].kind == "" {
			targets[p] = target
			if now.Sub(b.samples[p].at) >= nodeRepeatInterval {
				list = append(list, p)
			}
		}
	}
	eligibleCount = len(targets)
	// Large profiles progress on subsequent taps even if the first batch failed.
	sort.SliceStable(list, func(i, j int) bool { return b.samples[list[i]].at.Before(b.samples[list[j]].at) })
	if len(list) > nodeBatchLimit {
		list = list[:nodeBatchLimit]
	}
	plannedCount = len(list)
	b.mu.Unlock()
	// Preserve oldest-first admission and avoid holding the batch mutex
	// while inspecting addresses. Never change group or subscription order.
	common.SpreadProbeHosts(list, false)
	defer func() {
		if ctx.Err() != nil {
			diagnostic.terminal = classifyProbeError(ctx.Err(), "")
		}
		cancel()
		b.mu.Lock()
		if b.generation == gen {
			b.cancel = nil
		}
		b.mu.Unlock()
	}()
	queue := make(chan C.Proxy)
	var wg sync.WaitGroup
	for i := 0; i < nodeWorkers && i < len(list); i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for p := range queue {
				if ctx.Err() != nil {
					return
				}
				if !targets[p].current() {
					continue
				}
				// Only combined gestures compete with mobile website workers.
				// Keep standalone direct tests independent of background checks.
				if combined != nil && !combined.slots.Acquire(ctx) {
					return
				}
				single, stop := context.WithTimeout(ctx, nodeConnectTimeout)
				probeStarted := time.Now()
				reason := probeUnknown
				ms := probe(context.WithValue(single, probeDiagnosticContextKey{}, &reason), p, targets[p])
				// The adapter or resolver can return after its individual deadline
				// even if the overall batch is still alive. Never publish a late
				// positive RTT as a current measurement. Check before stop(),
				// which would otherwise cancel even a timely result.
				if err := single.Err(); err != nil {
					ms = unknownDisplayDelay
					reason = classifyProbeError(err, "")
				} else if deadline, ok := single.Deadline(); ok && !time.Now().Before(deadline) {
					// A deadline can pass before its timer goroutine publishes Err.
					ms = unknownDisplayDelay
					reason = probeTimeout
				} else if ms > 0 && ms < unknownDisplayDelay {
					reason = probeOK
				}
				probeElapsed := time.Since(probeStarted)
				stop()
				if combined != nil {
					combined.slots.Release()
				}
				ready := nodeProtectionReady()
				b.mu.Lock()
				valid := ready && gen == b.generation && ctx.Err() == nil && targets[p].current()
				if valid {
					b.samples[p] = nodeReading{at: time.Now(), ms: ms, target: targets[p]}
				}
				b.mu.Unlock()
				diagnostic.record(p.Type(), reason, !valid)
				if valid {
					diagnostic.recordNode(p, reason, probeElapsed)
				}
			}
		}()
	}
send:
	for _, p := range list {
		select {
		case <-ctx.Done():
			break send
		case queue <- p:
		}
	}
	close(queue)
	// All direct candidates have a worker. Overlap their slow tail only
	// after admission, including a fully throttled but still eligible batch.
	if combined != nil && eligibleCount > 0 && ctx.Err() == nil && b.nodeScopeCurrent(sc) && nodeProtectionReady() {
		combined.start()
	}
	wg.Wait()
	// Report a completed test only when this batch produced a current receipt.
	// An empty group, a network switch, or a provider replacement during the
	// probe must not be reported to the UI as a successful retest.
	b.mu.Lock()
	defer b.mu.Unlock()
	if gen != b.generation {
		return errNodeUnavailable
	}
	if len(list) == 0 {
		for p := range targets {
			if b.target(p, sc).kind != "" {
				return errNodeRecent
			}
		}
	}
	for _, p := range list {
		if r := b.samples[p]; !r.at.IsZero() && !r.at.Before(now) && b.target(p, sc).kind != "" && r.target == targets[p] {
			return nil
		}
	}
	return errNodeUnavailable
}

func measureNode(ctx context.Context, p C.Proxy, target nodeTarget) int {
	if runtime.GOOS == "android" {
		current, bind := app.ActiveNodeProbePath()
		if current == nil || !current() {
			observeProbe(ctx, probeProtection)
			return unknownDisplayDelay
		}
		path := &probeSocketPath{current: current, bind: bind}
		ms := measureNodeRTT(ctx, p, target, path)
		if !current() {
			observeProbe(ctx, probeProtection)
			return unknownDisplayDelay
		}
		return ms
	}
	return measureNodeRTT(ctx, p, target, nil)
}

func measureNodeRTT(ctx context.Context, p C.Proxy, target nodeTarget, path *probeSocketPath) int {
	// Preserve Mihomo resolution and adapter IP-family preference. Explicit
	// interface/mark routes aren't eligible. On Android, each actual probe
	// socket must be excluded by the captured VPN or bound to the verified
	// physical Network; there is no unprotected fallback.
	if dialer.DefaultSocketHook == nil || dialer.DefaultInterface.Load() != "" || dialer.DefaultRoutingMark.Load() != 0 {
		observeProbe(ctx, probeUnsupported)
		return unknownDisplayDelay
	}
	a, ok := p.Adapter().(interface{ DialOptions() []dialer.Option })
	if !ok {
		observeProbe(ctx, probeUnsupported)
		return unknownDisplayDelay
	}
	opts := a.DialOptions()
	switch target.kind {
	case "quic":
		return measureQUIC(ctx, p.Addr(), opts, target.serverName, path)
	case "tcp":
	default:
		observeProbe(ctx, probeUnsupported)
		return unknownDisplayDelay
	}
	var c net.Conn
	var err error
	if path != nil {
		c, err = path.dialContext(ctx, "tcp", p.Addr(), opts)
	} else {
		c, err = dialer.DialContext(ctx, "tcp", p.Addr(), opts...)
	}
	if err != nil {
		observeProbe(ctx, classifyProbeError(err, "tcp"))
		return unknownDisplayDelay
	}
	defer c.Close()
	// TCP_INFO measures the kernel's handshake RTT, not DNS, TLS, a proxy
	// authentication exchange or a HEAD request to a remote test origin.
	ms := nodeSocketRTT(c)
	if ms == unknownDisplayDelay {
		observeProbe(ctx, probeNoRTT)
	}
	return ms
}
