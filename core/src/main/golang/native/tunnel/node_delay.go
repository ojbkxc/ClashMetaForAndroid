package tunnel

import (
	"context"
	"net"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"github.com/metacubex/mihomo/component/dialer"
	C "github.com/metacubex/mihomo/constant"
	MT "github.com/metacubex/mihomo/tunnel"
)

// These results never enter Mihomo's health history or change proxy selection.
const (
	nodeWorkers        = 4
	nodeBatchLimit     = 32
	nodeBatchTimeout   = 12 * time.Second
	nodeConnectTimeout = 3 * time.Second
	nodeRepeatInterval = 5 * time.Second
)

type nodeTarget struct {
	kind       string
	serverName string // only for verified, single-port QUIC; never credentials
}

type nodeReading struct {
	at time.Time
	ms int
}

type nodeBatch struct {
	mu         sync.Mutex
	cancel     context.CancelFunc
	generation uint64
	// Only exact instances from the active parsed profile, not names or addresses.
	eligible map[C.Proxy]nodeTarget
	samples  map[C.Proxy]nodeReading
}

var nodes nodeBatch
var nodeRun = make(chan struct{}, 1)

func ConfigureNodeMeasurements(raw []map[string]any, parsed map[string]C.Proxy) {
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
	nodes.mu.Lock()
	defer nodes.mu.Unlock()
	nodes.invalidate()
	nodes.eligible = eligible
}

// Active dialers may be rebound by Android when the underlying network changes.
func InvalidateNodeDelays() {
	nodes.mu.Lock()
	defer nodes.mu.Unlock()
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

func (b *nodeBatch) result(p C.Proxy, now time.Time) (int, string) {
	b.mu.Lock()
	defer b.mu.Unlock()
	r := b.samples[p]
	if r.ms <= 0 || r.ms >= unknownDisplayDelay || r.at.IsZero() || now.Before(r.at) || now.Sub(r.at) > displayDelayMaxAge {
		return unknownDisplayDelay, ""
	}
	return r.ms, b.eligible[p].kind
}

// MeasureNodeDelays is a separate user gesture. Querying rows and ordinary
// provider health checks must not generate any additional node connections.
func MeasureNodeDelays(name string) {
	group := MT.Proxies()[name]
	if group == nil || group.Type() == C.Relay {
		return
	}
	g, ok := group.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		return
	}
	nodes.run(g.Proxies(), measureNode)
}

func (b *nodeBatch) run(candidates []C.Proxy, probe func(context.Context, C.Proxy, nodeTarget) int) {
	select {
	case nodeRun <- struct{}{}:
	default:
		return
	}
	defer func() { <-nodeRun }()
	b.mu.Lock()
	ctx, cancel := context.WithTimeout(context.Background(), nodeBatchTimeout)
	b.cancel = cancel
	gen := b.generation
	now := time.Now()
	list := make([]C.Proxy, 0, len(candidates))
	targets := make(map[C.Proxy]nodeTarget)
	for _, p := range candidates {
		if target := b.eligible[p]; target.kind != "" && targets[p].kind == "" && now.Sub(b.samples[p].at) >= nodeRepeatInterval {
			list = append(list, p)
			targets[p] = target
		}
	}
	// Large profiles progress on subsequent taps even if the first batch failed.
	sort.SliceStable(list, func(i, j int) bool { return b.samples[list[i]].at.Before(b.samples[list[j]].at) })
	if len(list) > nodeBatchLimit {
		list = list[:nodeBatchLimit]
	}
	b.mu.Unlock()
	defer func() {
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
				single, stop := context.WithTimeout(ctx, nodeConnectTimeout)
				ms := probe(single, p, targets[p])
				stop()
				b.mu.Lock()
				if gen == b.generation && ctx.Err() == nil {
					b.samples[p] = nodeReading{at: time.Now(), ms: ms}
				}
				b.mu.Unlock()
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
	wg.Wait()
}

func measureNode(ctx context.Context, p C.Proxy, target nodeTarget) int {
	// No net.Dial fallback. Respect Mihomo's Android VPN socket hook,
	// proxy-host resolver and adapter IP-family preference. The Android hook
	// overrides explicit interface/mark; those aren't eligible for direct test.
	if dialer.DefaultSocketHook == nil || dialer.DefaultInterface.Load() != "" || dialer.DefaultRoutingMark.Load() != 0 {
		return unknownDisplayDelay
	}
	a, ok := p.Adapter().(interface{ DialOptions() []dialer.Option })
	if !ok {
		return unknownDisplayDelay
	}
	opts := a.DialOptions()
	switch target.kind {
	case "quic":
		return measureQUIC(ctx, p.Addr(), opts, target.serverName)
	case "tcp":
	default:
		return unknownDisplayDelay
	}
	c, err := dialer.DialContext(ctx, "tcp", p.Addr(), opts...)
	if err != nil {
		return unknownDisplayDelay
	}
	defer c.Close()
	// TCP_INFO measures the kernel's handshake RTT, not DNS, TLS, a proxy
	// authentication exchange or a HEAD request to a remote test origin.
	return nodeSocketRTT(c)
}
