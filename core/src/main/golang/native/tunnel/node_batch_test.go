package tunnel

import (
	"context"
	"fmt"
	"slices"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	C "github.com/metacubex/mihomo/constant"
)

func TestMixedSubscriptionDirectBatchAndExplicitAlias(t *testing.T) {
	b := &nodeBatch{samples: map[C.Proxy]nodeReading{}, eligible: map[C.Proxy]nodeTarget{}}
	newRow := func(name string, kind C.AdapterType) C.Proxy {
		p := adapter.NewProxy(outbound.NewBase(outbound.BaseOption{Name: name, Type: kind, Addr: "fixture.invalid:443"}))
		if kind == C.AnyTLS || kind == C.Vless {
			b.eligible[p] = nodeTarget{kind: "tcp"}
		}
		return p
	}
	aliases := []C.Proxy{
		newRow("剩余流量：1 GB", C.AnyTLS), newRow("距离下次重置剩余: 2 天", C.AnyTLS),
		newRow("套餐到期: 2030-01-01", C.AnyTLS),
	}
	members := append(slices.Clone(aliases), newRow("group", C.Selector), newRow("DIRECT", C.Direct))
	if !slices.Equal(batchProbeMembers(members), members) {
		t.Fatal("groups and local actions must not suppress the only remote rows")
	}
	for i := 0; i < 18; i++ {
		kind := C.Hysteria2 // no safe direct probe in this fixture
		if i < 4 {
			kind = C.AnyTLS
		} else if i < 7 {
			kind = C.Vless
		}
		members = append(members, newRow(fmt.Sprintf("套餐到期优化-%d", i), kind))
	}
	before := slices.Clone(members)
	probe := func(context.Context, C.Proxy, nodeTarget) int { return 21 }
	if err := b.measureMembers(members, b.scope(nil), "", probe); err != nil {
		t.Fatal(err)
	}
	if !slices.Equal(before, members) || len(b.samples) != 7 {
		t.Fatal("changed manual group or measured the wrong number of direct endpoints")
	}
	for _, p := range aliases {
		if _, measured := b.samples[p]; measured {
			t.Fatal("an information alias consumed a direct probe")
		}
	}
	id := nodeID(aliases[0])
	if id == "" {
		t.Fatal("missing explicit instance ID")
	}
	if err := b.measureMembers(members, b.scope(nil), id, probe); err != nil || b.samples[aliases[0]].ms != 21 {
		t.Fatal("explicit test of an exact manual member was lost", err)
	}
}
