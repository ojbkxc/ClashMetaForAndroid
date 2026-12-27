package app

import "sync"

// Android JNI callback admission. The old common four-slot semaphore allowed
// slow UID lookups to occupy every slot and block socket protection before
// a new TCP/UDP connection could even start. Reserve two of the same four
// slots for protection without increasing concurrent Android Binder work.
type TunCallbackGate struct {
	total chan struct{}
	uid chan struct{}
	done chan struct{}
	closeOnce sync.Once
	lifetime sync.RWMutex
}

func NewTunCallbackGate() *TunCallbackGate {
	return &TunCallbackGate{
		total: make(chan struct{}, 4),
		uid: make(chan struct{}, 2),
		done: make(chan struct{}),
	}
}

func (g *TunCallbackGate) acquire(slots chan struct{}) bool {
	// Prefer shutdown before any admission; select alone can choose a
	// writable slot even when done has also closed.
	select {
	case <-g.done:
		return false
	default:
	}
	select {
	case <-g.done:
		return false
	case slots <- struct{}{}:
		select {
		case <-g.done:
			<-slots
			return false
		default:
			return true
		}
	}
}

// Run under a read lease only after admission. Close marks the gate unavailable
// before waiting for existing leases, so queued callbacks never invoke a
// retired JNI global reference.
func (g *TunCallbackGate) call(f func()) bool {
	if !g.acquire(g.total) {
		return false
	}
	defer func() { <-g.total }()
	g.lifetime.RLock()
	defer g.lifetime.RUnlock()
	select {
	case <-g.done:
		return false
	default:
		f()
		// The JNI call finished safely, but if the path retired during it
		// the result must not authorize a new socket or classify a flow.
		select {
		case <-g.done:
			return false
		default:
			return true
		}
	}
}

func (g *TunCallbackGate) Protect(f func() bool) bool {
	protected := false
	return g.call(func() { protected = f() }) && protected
}

func (g *TunCallbackGate) QueryUID(f func() int) int {
	if !g.acquire(g.uid) {
		return -1
	}
	defer func() { <-g.uid }()
	uid := -1
	if !g.call(func() { uid = f() }) {
		return -1
	}
	return uid
}

// Stop admission and wait for in-flight callbacks to finish. The caller may
// now destroy the JNI global reference, but no exclusive lease is held across
// the underlying TUN listener's Close (which can wait on its own goroutines).
func (g *TunCallbackGate) CloseAndWait() {
	g.closeOnce.Do(func() { close(g.done) })
	g.lifetime.Lock()
	g.lifetime.Unlock()
}
