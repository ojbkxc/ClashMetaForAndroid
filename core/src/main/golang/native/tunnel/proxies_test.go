package tunnel

import (
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	P "github.com/metacubex/mihomo/adapter/provider"
	C "github.com/metacubex/mihomo/constant"
	CP "github.com/metacubex/mihomo/constant/provider"
)

func TestDisplayDelayMatchesCurrentGroup(t *testing.T) {
	now := time.Unix(2000, 0)
	sample := func(age time.Duration, delay uint16) C.DelayHistory {
		return C.DelayHistory{Time: now.Add(-age), Delay: delay}
	}
	history := map[string]C.ProxyState{
		"node":   {Alive: true, History: []C.DelayHistory{sample(0, 43)}},
		"panel":  {Alive: true, History: []C.DelayHistory{sample(0, 230)}},
		"failed": {Alive: false, History: []C.DelayHistory{sample(time.Minute, 75), sample(0, 0)}},
		"zero":   {Alive: true, History: []C.DelayHistory{sample(0, 0)}},
		"stale":  {Alive: true, History: []C.DelayHistory{sample(displayDelayMaxAge+time.Second, 50)}},
		"future": {Alive: true, History: []C.DelayHistory{sample(-time.Second, 1)}},
		"slow":   {Alive: true, History: []C.DelayHistory{sample(time.Minute, 40000)}},
		"":       {Alive: true, History: []C.DelayHistory{sample(0, 12)}},
	}
	for url, want := range map[string]int{
		"node": 43, "panel": 230, "slow": 40000,
		"missing": unknownDisplayDelay, "failed": unknownDisplayDelay, "zero": unknownDisplayDelay,
		"stale": unknownDisplayDelay, "future": unknownDisplayDelay, "": unknownDisplayDelay,
	} {
		if got := displayDelay(history, url, now); got != want {
			t.Errorf("displayDelay(%q) = %d, want %d", url, got, want)
		}
	}
}

type delayTestProvider struct{ CP.ProxyProvider }

func (delayTestProvider) Name() string { return P.ReservedName }

type delayTestGroup struct {
	outboundgroup.ProxyGroup
	kind C.AdapterType
	name string
	meta string
	pds  []CP.ProxyProvider
}

func (g delayTestGroup) Type() C.AdapterType           { return g.kind }
func (g delayTestGroup) Name() string                  { return g.name }
func (g delayTestGroup) Providers() []CP.ProxyProvider { return g.pds }
func (g delayTestGroup) MarshalJSON() ([]byte, error)  { return []byte(g.meta), nil }

func TestGroupDelayURL(t *testing.T) {
	for _, tt := range []struct {
		group delayTestGroup
		want  string
	}{
		{delayTestGroup{kind: C.URLTest, meta: `{"testUrl":"https://target.test/204"}`}, "https://target.test/204"},
		{delayTestGroup{kind: C.Selector, name: "select", meta: `{"testUrl":""}`}, C.DefaultTestURL},
		{delayTestGroup{kind: C.Selector, name: "GLOBAL", meta: `{"testUrl":""}`, pds: []CP.ProxyProvider{delayTestProvider{}}}, ""},
		{delayTestGroup{kind: C.Fallback, meta: `{}`}, ""},
		{delayTestGroup{kind: C.Selector, meta: `garbled`}, ""},
	} {
		if got := groupDelayURL(tt.group); got != tt.want {
			t.Errorf("groupDelayURL(%s) = %q, want %q", tt.group.meta, got, tt.want)
		}
	}
}
