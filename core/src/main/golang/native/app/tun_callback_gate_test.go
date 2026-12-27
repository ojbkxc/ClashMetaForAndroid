package app

import (
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func receiveGate[T any](t *testing.T, ch <-chan T) T {
	t.Helper()
	select {
	case got := <-ch:
		return got
	case <-time.After(5 * time.Second):
		t.Fatal("callback gate blocked")
		var zero T
		return zero
	}
}

func TestTunCallbackGateReservesProtectionUnderUIDLoad(t *testing.T) {
	g := NewTunCallbackGate()
	release := make(chan struct{})
	var releaseOnce sync.Once
	defer releaseOnce.Do(func() { close(release) })
	uidStarted := make(chan struct{}, 4)
	uidResult := make(chan int, 4)
	for i := 0; i < 4; i++ {
		go func() {
			uidResult <- g.QueryUID(func() int {
				uidStarted <- struct{}{}
				<-release
				return 17
			})
		}()
	}
	receiveGate(t, uidStarted)
	receiveGate(t, uidStarted)
	// Two UID callers are busy and the other two are queued. Protection
	// must still run immediately, with the same global four-callback cap.
	markStarted := make(chan struct{}, 2)
	markResult := make(chan bool, 2)
	for i := 0; i < 2; i++ {
		go func() {
			markResult <- g.Protect(func() bool {
				markStarted <- struct{}{}
				<-release
				return true
			})
		}()
	}
	receiveGate(t, markStarted)
	receiveGate(t, markStarted)
	if len(g.total) != 4 || len(g.uid) != 2 {
		t.Fatalf("wrong admission limits: total=%d uid=%d", len(g.total), len(g.uid))
	}
	select {
	case <-uidStarted:
		t.Fatal("extra UID callback consumed reserved capacity")
	default:
	}
	releaseOnce.Do(func() { close(release) })
	for i := 0; i < 4; i++ {
		if receiveGate(t, uidResult) != 17 {
			t.Fatal("UID lookup lost its result")
		}
	}
	for i := 0; i < 2; i++ {
		if !receiveGate(t, markResult) {
			t.Fatal("protection unexpectedly failed")
		}
	}
	g.CloseAndWait()
}

func TestTunCallbackGateStopsQueuedWorkAndDrainsBeforeRelease(t *testing.T) {
	g := NewTunCallbackGate()
	release := make(chan struct{})
	var releaseOnce sync.Once
	defer releaseOnce.Do(func() { close(release) })
	started := make(chan struct{}, 4)
	activeMarks := make(chan bool, 4)
	for i := 0; i < 4; i++ {
		go func() {
			activeMarks <- g.Protect(func() bool {
				started <- struct{}{}
				<-release
				return true
			})
		}()
	}
	for i := 0; i < 4; i++ {
		receiveGate(t, started)
	}

	var unexpected atomic.Int32
	queuedMarks := make(chan bool, 3)
	queuedUID := make(chan int, 3)
	for i := 0; i < 3; i++ {
		go func() { queuedMarks <- g.Protect(func() bool { unexpected.Add(1); return true }) }()
		go func() { queuedUID <- g.QueryUID(func() int { unexpected.Add(1); return 18 }) }()
	}
	closed := make(chan struct{}, 2)
	go func() { g.CloseAndWait(); closed <- struct{}{} }()
	go func() { g.CloseAndWait(); closed <- struct{}{} }()
	receiveGate(t, g.done)
	for i := 0; i < 3; i++ {
		if receiveGate(t, queuedMarks) || receiveGate(t, queuedUID) != -1 {
			t.Fatal("queued callback survived shutdown")
		}
	}
	select {
	case <-closed:
		t.Fatal("close returned while live JNI callbacks remained")
	default:
	}
	if g.Protect(func() bool { unexpected.Add(1); return true }) ||
		g.QueryUID(func() int { unexpected.Add(1); return 1 }) != -1 {
		t.Fatal("retired callback was accepted")
	}
	// Release only once even if an assertion aborts above.
	releaseOnce.Do(func() { close(release) })
	for i := 0; i < 4; i++ {
		if receiveGate(t, activeMarks) {
			t.Fatal("callback result from retired TUN path authorized new socket")
		}
	}
	receiveGate(t, closed)
	receiveGate(t, closed)
	g.CloseAndWait()
	if unexpected.Load() != 0 {
		t.Fatal("queued/retired callback was invoked")
	}
}

func BenchmarkTunCallbackGate(b *testing.B) {
	g := NewTunCallbackGate()
	defer g.CloseAndWait()
	b.Run("protect", func(b *testing.B) {
		b.ReportAllocs()
		for i := 0; i < b.N; i++ {
			if !g.Protect(func() bool { return true }) { b.Fatal("unexpected failure") }
		}
	})
	b.Run("uid", func(b *testing.B) {
		b.ReportAllocs()
		for i := 0; i < b.N; i++ {
			if g.QueryUID(func() int { return 7 }) != 7 { b.Fatal("unexpected failure") }
		}
	})
}
