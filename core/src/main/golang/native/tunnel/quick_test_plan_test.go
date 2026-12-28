package tunnel

import (
	"context"
	"errors"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"cfa/native/common"

	C "github.com/metacubex/mihomo/constant"
)

func mixedQuickGroup() (*nodeBatch, []C.Proxy) {
	b := &nodeBatch{eligible: map[C.Proxy]nodeTarget{}, samples: map[C.Proxy]nodeReading{}}
	var list []C.Proxy
	for kind, count := range map[C.AdapterType]int{C.Vless: 4, C.AnyTLS: 4, C.Hysteria2: 11} {
		for i := 0; i < count; i++ {
			p := sampleProxy("fixture.invalid:443", kind)
			if kind != C.Hysteria2 {
				b.eligible[p] = nodeTarget{kind: "tcp"}
			}
			list = append(list, p)
		}
	}
	return b, list
}

func TestQuickTestOverlapsSlowTailAndRespectsBudget(t *testing.T) {
	b, list := mixedQuickGroup()
	slots := common.NewProbeSlots()
	var direct, active, peak atomic.Int32
	enter := func() {
		n := active.Add(1)
		for old := peak.Load(); n > old; old = peak.Load() {
			if peak.CompareAndSwap(old, n) {
				break
			}
		}
	}
	directStarted, release := make(chan struct{}), make(chan struct{})
	probe := func(ctx context.Context, p C.Proxy, _ nodeTarget) int {
		enter()
		defer active.Add(-1)
		if p.Type() == C.Hysteria2 {
			t.Error("unexpected direct QUIC probe")
		}
		if direct.Add(1) == 1 {
			close(directStarted)
			select {
			case <-release:
			case <-ctx.Done():
				t.Error("website batch waited for the last endpoint")
			}
		}
		return 42
	}
	health := func() error {
		<-directStarted
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		var wg sync.WaitGroup
		started := make(chan struct{}, len(list))
		for range list {
			wg.Add(1)
			go func() {
				defer wg.Done()
				if !slots.Acquire(ctx) {
					t.Error("no probe slot")
					return
				}
				defer slots.Release()
				enter()
				defer active.Add(-1)
				started <- struct{}{}
				<-release
			}()
		}
		for i := 1; i < common.ProbeWorkers; i++ {
			select {
			case <-started:
			case <-ctx.Done():
				t.Error("idle slots did not serve website checks")
			}
		}
		close(release)
		wg.Wait()
		if len(started) != len(list)-(common.ProbeWorkers-1) {
			t.Error("website checks missing")
		}
		return nil
	}
	if err := b.runCombined(list, b.scope(nil), slots, probe, health); err != nil {
		t.Fatal(err)
	}
	if peak.Load() != 6 || direct.Load() != 8 || len(slots) != 0 || len(b.samples) != 8 {
		t.Fatalf("peak=%d direct=%d slots=%d samples=%d", peak.Load(), direct.Load(), len(slots), len(b.samples))
	}
}

func TestQuickTestAdmissionAndRetirement(t *testing.T) {
	b, list := mixedQuickGroup()
	sc, slots := b.scope(nil), common.NewProbeSlots()
	var calls int
	probe := func(context.Context, C.Proxy, nodeTarget) int { return 50 }
	run := func(list []C.Proxy, sc nodeScope) error {
		return b.runCombined(list, sc, slots, probe, func() error { calls++; return nil })
	}
	nodeRun <- struct{}{}
	err := run(list, sc)
	<-nodeRun
	if err != errNodeBusy || run(nil, sc) != errNodeUnavailable || run(list, nodeScope{gen: 1}) != errNodeUnavailable || calls != 0 {
		t.Fatal("unadmitted work started a website check")
	}
	if run(list, sc) != nil || run(list, sc) != errNodeRecent || calls != 2 {
		t.Fatal("recent endpoints should still permit a website check")
	}
	failure := errors.New("website dispatch failed")
	if got := b.runCombined(list, sc, slots, probe, func() error { return failure }); got != failure {
		t.Fatal("missing website error", got)
	}
	if got := b.runCombined(list, sc, slots, probe, func() error {
		b.mu.Lock()
		b.invalidate()
		b.mu.Unlock()
		return nil
	}); got != errNodeUnavailable || len(slots) != 0 {
		t.Fatal("completion reported after handoff", got)
	}
}
