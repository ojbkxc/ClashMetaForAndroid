package tunnel

import (
	"sync/atomic"
	"testing"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"github.com/metacubex/mihomo/constant/provider"
)

type healthFixtureProvider struct {
	provider.ProxyProvider
	version atomic.Uint32
	calls atomic.Int32
	count int
}

func (p *healthFixtureProvider) Version() uint32 { return p.version.Load() }
func (p *healthFixtureProvider) Count() int { return p.count }
func (p *healthFixtureProvider) HealthCheck() { p.calls.Add(1) }

type healthFixtureGroup struct {
	outboundgroup.ProxyGroup
	providers []provider.ProxyProvider
}

func (g healthFixtureGroup) Providers() []provider.ProxyProvider { return g.providers }

func TestHealthTargetsDeduplicateAcrossGroupsAndSkipEmpty(t *testing.T) {
	a := &healthFixtureProvider{count: 18}
	b := &healthFixtureProvider{count: 2}
	empty := &healthFixtureProvider{}
	targets := healthTargets(
		healthFixtureGroup{providers: []provider.ProxyProvider{a, nil, a, empty}},
		healthFixtureGroup{providers: []provider.ProxyProvider{a, b}},
	)
	if len(targets) != 2 || !healthTargetsCurrent(targets) {
		t.Fatalf("unexpected health target inventory: %v", targets)
	}
	runHealthTargets(targets, func() bool { return healthTargetsCurrent(targets) })
	if a.calls.Load() != 1 || b.calls.Load() != 1 || empty.calls.Load() != 0 {
		t.Fatal("duplicated a shared provider or checked an empty provider")
	}
	a.version.Add(1)
	if healthTargetsCurrent(targets) {
		t.Fatal("accepted stale target version")
	}
	runHealthTargets(targets, func() bool { return healthTargetsCurrent(targets) })
	if a.calls.Load() != 1 || b.calls.Load() != 1 {
		t.Fatal("dispatched stale health inventory")
	}
}

func TestHealthTargetsRejectUnavailableGroupAndChangedBeforeDispatch(t *testing.T) {
	if healthTargetsCurrent(nil) {
		t.Fatal("empty provider inventory reported success")
	}
	a := &healthFixtureProvider{count: 18}
	runHealthTargets(healthTargets(healthFixtureGroup{providers: []provider.ProxyProvider{a}}), func() bool { return false })
	if a.calls.Load() != 0 {
		t.Fatal("dispatched check against replaced group/path")
	}
}
