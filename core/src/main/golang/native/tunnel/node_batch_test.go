package tunnel

import (
	"context"
	"fmt"
	"slices"
	"testing"
	"time"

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

// A resolver/adapter can return a successful-looking RTT even after context
// expiry. The individual timeout must not be mistaken for a successful
// measurement just because other workers still hold an active batch.
func TestIndividualNodeDeadlineDoesNotPublishLateSuccess(t *testing.T) {
	p := sampleProxy("127.0.0.1:443", C.Vless)
	b := &nodeBatch{
		eligible: map[C.Proxy]nodeTarget{p: {kind: "tcp"}},
		samples:  map[C.Proxy]nodeReading{},
	}
	// No real socket: return a positive value only after the per-node
	// deadline. The overall 12-second batch must still be active.
	if err := b.runScoped([]C.Proxy{p}, b.scope(nil), func(ctx context.Context, _ C.Proxy, _ nodeTarget) int {
		<-ctx.Done()
		return 18
	}); err != nil {
		t.Fatal("a current failed attempt should complete with a failure receipt", err)
	}
	ms, kind, state, ttl := b.state(p, time.Now(), b.scope(nil))
	if ms != unknownDisplayDelay || kind != "" || state != "failed" || ttl <= 0 {
		t.Fatalf("late success leaked to direct RTT display: %d/%s/%s/%d", ms, kind, state, ttl)
	}
}

// A mixed subscription can have four AnyTLS and three TCP VLESS endpoints
// eligible for direct measurement. Hold the first wave until six are in flight.
func TestMixedDirectSixWorkers(t *testing.T) {
	b := &nodeBatch{samples: map[C.Proxy]nodeReading{}, eligible: map[C.Proxy]nodeTarget{}}
	var members []C.Proxy
	for i := 0; i < 7; i++ {
		kind := C.AnyTLS
		if i >= 4 {
			kind = C.Vless
		}
		p := sampleProxy(fmt.Sprintf("127.0.0.1:%d", 443+i), kind)
		b.eligible[p] = nodeTarget{kind: "tcp"}
		members = append(members, p)
	}
	started := make(chan struct{}, 7)
	release := make(chan struct{})
	done := make(chan error, 1)
	go func() {
		done <- b.measureMembers(members, b.scope(nil), "", func(ctx context.Context, _ C.Proxy, _ nodeTarget) int {
			started <- struct{}{}
			select {
			case <-release:
				return 20
			case <-ctx.Done():
				return 0
			}
		})
	}()
	timeout := time.NewTimer(2 * time.Second)
	defer timeout.Stop()
	for i := 0; i < 6; i++ {
		select {
		case <-started:
		case <-timeout.C:
			close(release)
			err := <-done
			t.Fatalf("only %d probes started before release: %v", i, err)
		}
	}
	close(release)
	if err := <-done; err != nil || len(b.samples) != 7 || nodeWorkers != 6 {
		t.Fatalf("workers=%d samples=%d err=%v", nodeWorkers, len(b.samples), err)
	}
}
