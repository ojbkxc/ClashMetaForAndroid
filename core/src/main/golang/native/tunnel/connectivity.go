package tunnel

import (
	"sync"
	"time"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/constant/provider"
	"github.com/metacubex/mihomo/tunnel"
)

type healthTarget struct {
	provider provider.ProxyProvider
	version  uint32
}

func healthTargets(groups ...outboundgroup.ProxyGroup) []healthTarget {
	var targets []healthTarget
	seen := make(map[provider.ProxyProvider]bool)
	for _, g := range groups {
		for _, pr := range g.Providers() {
			if pr == nil || seen[pr] || pr.Count() == 0 {
				continue
			}
			seen[pr] = true
			targets = append(targets, healthTarget{pr, pr.Version()})
		}
	}
	return targets
}

func healthTargetsCurrent(targets []healthTarget) bool {
	if len(targets) == 0 {
		return false
	}
	for _, target := range targets {
		if target.provider.Version() != target.version {
			return false
		}
	}
	return true
}

func routeHealthGenerationCurrent(gen uint64) bool {
	nodes.mu.Lock()
	defer nodes.mu.Unlock()
	return nodes.generation == gen
}

func runHealthTargets(targets []healthTarget, current func() bool) {
	// The pinned Mihomo implementation already bounds checks within each
	// provider. Do not multiply its concurrency by an unbounded count of
	// providers. One worker runs in the caller, the second is optional.
	const maxWorkers = 2
	workers := len(targets)
	if workers > maxWorkers {
		workers = maxWorkers
	}
	if workers == 0 {
		return
	}
	stride := func(start int) {
		for i := start; i < len(targets); i += workers {
			target := targets[i]
			if !current() {
				return
			}
			if target.provider.Version() == target.version {
				target.provider.HealthCheck()
			}
		}
	}
	if workers == 1 {
		stride(0)
		return
	}
	var wg sync.WaitGroup
	wg.Add(1)
	go func() {
		defer wg.Done()
		stride(1)
	}()
	stride(0)
	wg.Wait()
}

func HealthCheck(name string) error {
	return healthCheckFor(name, nil, 0)
}

func healthCheckFor(name string, expected C.Proxy, expectedGen uint64) (resultErr error) {
	started := time.Now()
	providers := 0
	defer func() {
		elapsed := time.Since(started)
		writeNetworkDiagnostic("health", "all", "batch", probeBatchStatus(resultErr), 1, elapsed)
		writeNetworkDiagnostic("health", "all", "batch", "providers", providers, elapsed)
	}()
	gen := nodes.beginRouteHealth()
	defer func() { nodes.finishRouteHealth(gen, time.Now()) }()
	p := tunnel.Proxies()[name]
	if p == nil || (expected != nil && (p != expected || gen != expectedGen)) {
		return errNodeUnavailable
	}
	g, ok := p.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		return errNodeUnavailable
	}

	targets := healthTargets(g)
	providers = len(targets)
	current := func() bool {
		return routeHealthGenerationCurrent(gen) && tunnel.Proxies()[name] == p && healthTargetsCurrent(targets)
	}
	if !current() {
		return errNodeUnavailable
	}
	runHealthTargets(targets, current)
	// Completion describes the requested current provider check, not a claim
	// that its URLs succeeded. Fail closed when the group/path was replaced.
	if !current() {
		return errNodeUnavailable
	}
	logWebsiteDiagnostic(g, gen, started, current)
	return nil
}

func HealthCheckAll() {
	started := time.Now()
	gen := nodes.beginRouteHealth()
	defer func() { nodes.finishRouteHealth(gen, time.Now()) }()
	var groups []outboundgroup.ProxyGroup
	currentGroups := make(map[string]C.Proxy)
	proxies := tunnel.Proxies()
	for _, name := range QueryProxyGroupNames(false) {
		p := proxies[name]
		if p == nil {
			continue
		}
		if group, ok := p.Adapter().(outboundgroup.ProxyGroup); ok {
			groups = append(groups, group)
			currentGroups[name] = p
		}
	}
	// A provider shared by many visible groups has only one configured
	// health-check inventory; invoke it once for the entire request.
	targets := healthTargets(groups...)
	current := func() bool {
		if !routeHealthGenerationCurrent(gen) || !healthTargetsCurrent(targets) {
			return false
		}
		active := tunnel.Proxies()
		for name, p := range currentGroups {
			if active[name] != p {
				return false
			}
		}
		return true
	}
	runHealthTargets(targets, current)
	status := "unavailable_or_changed"
	if current() {
		status = "complete"
	}
	elapsed := time.Since(started)
	writeNetworkDiagnostic("health", "all", "batch", status, 1, elapsed)
	writeNetworkDiagnostic("health", "all", "batch", "providers", len(targets), elapsed)
}
