package tunnel

import (
	"context"
	"errors"

	"cfa/native/common"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"github.com/metacubex/mihomo/adapter/provider"
	C "github.com/metacubex/mihomo/constant"
	MT "github.com/metacubex/mihomo/tunnel"
)

// Returned before either phase is dispatched. Custom providers keep the
// existing two-phase plan, including a fresh coverage read after direct tests.
var errSeparateChecks = errors.New("node_separate_checks")

func MeasureQuickTest(name string) error {
	group := MT.Proxies()[name]
	if group == nil || group.Type() == C.Relay {
		return errNodeUnavailable
	}
	g, ok := group.Adapter().(outboundgroup.ProxyGroup)
	if !ok {
		return errNodeUnavailable
	}
	providers := g.Providers()
	if len(providers) != 1 {
		return errSeparateChecks
	}
	pd, ok := providers[0].(*provider.CompatibleProvider)
	if !ok {
		return errSeparateChecks
	}
	sc := nodes.scope(providers)
	slots, shared := pd.MobileProbeSlots()
	if !shared {
		return errSeparateChecks
	}
	if slots == nil {
		return errNodeUnavailable
	}
	if MT.Proxies()[name] != group {
		return errNodeUnavailable
	}
	return nodes.runCombined(batchProbeMembers(g.Proxies()), sc, slots, measureNode, func() error {
		if current, ok := pd.MobileProbeSlots(); !ok || current != slots {
			return errNodeUnavailable
		}
		return healthCheckFor(name, group, sc.gen)
	})
}

type combinedCheck struct {
	slots  common.ProbeSlots
	health func() error
	done   chan error
}

func (c *combinedCheck) start() {
	c.done = make(chan error, 1)
	go func() { c.done <- c.health() }()
}

// Drain both phases, even when a network change cancels the direct workers.
// The UI gate must not reopen while a dispatched website check is in flight.
func (b *nodeBatch) runCombined(list []C.Proxy, sc nodeScope, slots common.ProbeSlots, probe func(context.Context, C.Proxy, nodeTarget) int, health func() error) error {
	check := &combinedCheck{slots: slots, health: health}
	direct := b.runDirect(list, sc, probe, check)
	if check.done == nil {
		if direct == nil || direct == errNodeRecent {
			return errNodeUnavailable
		}
		return direct
	}
	website := <-check.done
	if !b.nodeScopeCurrent(sc) {
		return errNodeUnavailable
	}
	if direct != nil && direct != errNodeRecent {
		return direct
	}
	if website != nil {
		return website
	}
	return direct
}
