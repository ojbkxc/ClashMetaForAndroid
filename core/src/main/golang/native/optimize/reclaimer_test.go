package optimize

import (
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestReclaimerCoalescesConcurrentRequestsAndAllowsLaterTrim(t *testing.T) {
	var r Reclaimer
	var count atomic.Int32
	started, unblock := make(chan struct{}), make(chan struct{})
	if !r.Request(func() {
		count.Add(1)
		close(started)
		<-unblock
	}) {
		t.Fatal("initial pressure request rejected")
	}
	<-started
	var wg sync.WaitGroup
	for i := 0; i < 64; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			if r.Request(func() { count.Add(1) }) {
				t.Error("overlapping reclamation accepted")
			}
		}()
	}
	wg.Wait()
	close(unblock)
	deadline := time.Now().Add(time.Second)
	for !r.Request(func() { count.Add(1) }) {
		if time.Now().After(deadline) {
			t.Fatal("later pressure request rejected")
		}
		time.Sleep(time.Millisecond)
	}
	for r.active.Load() && time.Now().Before(deadline) {
		time.Sleep(time.Millisecond)
	}
	if count.Load() != 2 {
		t.Fatalf("expected one collection per independent pressure interval, got %d", count.Load())
	}
}
