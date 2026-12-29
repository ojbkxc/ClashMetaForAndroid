package config

import (
	"context"
	"reflect"
	"slices"
	"sync"
	"time"

	"cfa/native/common"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"github.com/metacubex/mihomo/adapter/provider"
	"github.com/metacubex/mihomo/common/singledo"
	"github.com/metacubex/mihomo/common/utils"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
)

// A URL-test group and a fallback group often check the very same static
// adapters at startup. Their health history already lives on each proxy,
// keyed by URL. Share only an identical, standard 204 workload.
type mobileHealth struct {
	order     []C.Proxy
	automatic []*outboundgroup.URLTest
	mu        sync.Mutex
	path      *healthPath
	retired   bool
}

type healthPath struct {
	ctx    context.Context
	cancel context.CancelFunc
	slots  common.ProbeSlots
	scope  adapter.URLTestScope
	once   *singledo.Single[struct{}]
}

func (h *mobileHealth) resume() {
	if h == nil {
		return
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.retired || h.path != nil {
		return
	}
	ctx, cancel := context.WithCancel(context.Background())
	// Match the pinned provider's one-second duplicate suppression window.
	h.path = &healthPath{slots: common.NewProbeSlots(), ctx: ctx, cancel: cancel, once: singledo.NewSingle[struct{}](time.Second)}
}

func (h *mobileHealth) stop(retire bool) {
	if h == nil {
		return
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	h.retired = h.retired || retire
	if path := h.path; path != nil {
		h.path = nil
		path.scope.Expire()
		path.cancel()
	}
}

func (h *mobileHealth) slots() chan struct{} {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.path == nil {
		return nil
	}
	return h.path.slots
}

func (h *mobileHealth) check(owner context.Context) {
	h.mu.Lock()
	path := h.path
	h.mu.Unlock()
	if path == nil || owner.Err() != nil {
		return
	}
	path.once.Do(func() (struct{}, error) {
		ctx, cancel := context.WithCancel(path.scope.Bind(path.ctx))
		defer cancel()
		stop := context.AfterFunc(owner, cancel)
		defer stop()
		runMobileChecks(ctx, h.order, path.slots)
		// A manual selector or fallback can own this shared batch. Drop
		// the automatic group's cached choice without touching its pin.
		h.mu.Lock()
		if h.path == path && ctx.Err() == nil {
			for _, g := range h.automatic {
				g.InvalidateMobileChoice()
			}
		}
		h.mu.Unlock()
		return struct{}{}, nil
	})
}

// Start the timeout only when a worker takes the node. Use normal Mihomo
// URLTest so handshake, HTTPS status, diagnostics and routing history agree.
func runMobileChecks(ctx context.Context, order []C.Proxy, slots common.ProbeSlots) {
	ctx = adapter.WithDiagnosticBatch(ctx)
	const workers = common.ProbeWorkers
	status := utils.IntRanges[uint16]{utils.NewRange[uint16](204, 204)}
	queue := make(chan C.Proxy)
	var wg sync.WaitGroup
	for i := 0; i < workers && i < len(order); i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for p := range queue {
				if !slots.Acquire(ctx) {
					return
				}
				single, stop := context.WithTimeout(ctx, 5*time.Second)
				_, _ = p.URLTest(single, C.DefaultTestURL, status)
				stop()
				slots.Release()
			}
		}()
	}
dispatch:
	for _, p := range order {
		select {
		case queue <- p:
		case <-ctx.Done():
			break dispatch
		}
	}
	close(queue)
	wg.Wait()
}

// Round robin in measurement order only. A long run of stalled UDP nodes
// must not monopolize the first wave ahead of every TCP route, or vice versa.
func mobileCheckOrder(members []C.Proxy) []C.Proxy {
	var buckets [len(protocolNames)][]C.Proxy
	for _, p := range members {
		idx := setupProtocol(p.Type())
		if idx < 0 {
			return nil
		}
		buckets[idx] = append(buckets[idx], p)
	}
	order := make([]C.Proxy, 0, len(members))
	// Cover each protocol in the first six slots. Then distribute the
	// remaining nodes proportionally so a large Hy2 bucket cannot form
	// a long homogeneous tail.
	for len(order) < len(members) && len(order) < common.ProbeWorkers {
		for i, bucket := range buckets {
			if len(bucket) > 0 && len(order) < common.ProbeWorkers {
				order = append(order, bucket[0])
				buckets[i] = bucket[1:]
			}
		}
	}
	remaining := len(members) - len(order)
	var weight, credit [len(protocolNames)]int
	for i, bucket := range buckets {
		weight[i] = len(bucket)
	}
	for len(order) < len(members) {
		pick := -1
		for i, bucket := range buckets {
			if len(bucket) == 0 {
				continue
			}
			credit[i] += weight[i]
			if pick < 0 || credit[i] > credit[pick] {
				pick = i
			}
		}
		order = append(order, buckets[pick][0])
		buckets[pick] = buckets[pick][1:]
		credit[pick] -= remaining
	}
	common.SpreadProbeHosts(order, true)
	return order
}

// Only an exact information label duplicating an ordinary transport may be
// omitted from a selector's batch. Never retain raw options after matching.
func duplicateHint(row map[string]any, rows []map[string]any) bool {
candidates:
	for _, candidate := range rows {
		name, ok := candidate["name"].(string)
		if !ok || common.IsSubscriptionHint(name) || len(row) != len(candidate) {
			continue
		}
		for key, value := range row {
			if key == "name" {
				continue
			}
			if other, exists := candidate[key]; !exists || !reflect.DeepEqual(value, other) {
				continue candidates
			}
		}
		return true
	}
	return false
}

// Install before hub.ApplyConfig. Only explicitly enumerated groups covering
// this profile's entire ordered inventory qualify. Never flatten arbitrary
// nested groups, custom checks, provider filters or different node instances.
func prepareMobileHealth(raw *config.RawConfig, cfg *config.Config) *mobileHealth {
	if len(raw.Proxy) == 0 || len(raw.Proxy) > 64 || len(raw.ProxyProvider) != 0 {
		return nil
	}
	var members []C.Proxy
	aliases := make(map[C.Proxy]bool)
	for _, row := range raw.Proxy {
		name, _ := row["name"].(string)
		p := cfg.Proxies[name]
		if p == nil {
			return nil
		}
		if _, ok := p.Adapter().(*mobileTransport); !ok {
			return nil
		}
		if common.IsSubscriptionHint(name) {
			if duplicateHint(row, raw.Proxy) {
				aliases[p] = true
			}
			continue
		}
		members = append(members, p)
	}
	if len(members) == 0 {
		return nil
	}
	h := &mobileHealth{order: mobileCheckOrder(members)}
	if len(h.order) == 0 {
		return nil
	}
	automatic := make(map[C.Proxy]bool)
	for _, selector := range []bool{false, true} {
		for _, row := range raw.ProxyGroup {
			name, _ := row["name"].(string)
			p := cfg.Proxies[name]
			if p == nil || (p.Type() == C.Selector) != selector {
				continue
			}
			if !selector && p.Type() != C.URLTest && p.Type() != C.Fallback {
				continue
			}
			g, ok := p.Adapter().(outboundgroup.ProxyGroup)
			if !ok || len(g.Providers()) != 1 || !plainHealthGroup(row) {
				continue
			}
			pd, ok := g.Providers()[0].(*provider.CompatibleProvider)
			if !ok || pd != cfg.Providers[name] {
				continue
			}
			list := pd.Proxies()
			if selector {
				// A nested automatic group already covers exactly these same
				// leaves. Test the visible nodes once, never change selection.
				if len(automatic) == 0 {
					continue
				}
				list = slices.DeleteFunc(slices.Clone(list), func(m C.Proxy) bool { return automatic[m] || aliases[m] })
			}
			if !slices.Equal(list, members) || !pd.BindMobileCheck(h.check, h.slots) {
				continue
			}
			if !selector {
				automatic[p] = true
				if group, ok := g.(*outboundgroup.URLTest); ok {
					h.automatic = append(h.automatic, group)
				}
			}
		}
	}
	if len(automatic) == 0 {
		return nil
	}
	h.resume()
	return h
}

func plainHealthGroup(row map[string]any) bool {
	for key := range row {
		switch key {
		case "name", "type", "proxies", "url", "expected-status", "interval", "lazy", "hidden", "icon", "tolerance":
		default:
			return false
		}
	}
	return true
}
