package optimize

import "sync/atomic"

// Reclaimer coalesces simultaneous explicit memory-pressure requests. The
// caller's work never blocks on reclamation; a later independent request is
// always allowed, including a critical OS trim after an earlier trim.
type Reclaimer struct {
	active atomic.Bool
}

// Request returns whether this call started a reclamation.
func (r *Reclaimer) Request(reclaim func()) bool {
	if !r.active.CompareAndSwap(false, true) {
		return false
	}
	go func() {
		defer r.active.Store(false)
		reclaim()
	}()
	return true
}
