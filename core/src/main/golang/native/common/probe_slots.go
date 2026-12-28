package common

import "context"

// Combined checks reuse idle direct workers' capacity. A simultaneous
// automatic mobile check uses the same budget. User traffic never waits here.
const ProbeWorkers = 6

// A path owns its slots. A late dial on a retired network cannot starve
// the new network while it unwinds.
type ProbeSlots chan struct{}

func NewProbeSlots() ProbeSlots { return make(ProbeSlots, ProbeWorkers) }

func (s ProbeSlots) Acquire(ctx context.Context) bool {
	select {
	case s <- struct{}{}:
		if ctx.Err() != nil {
			s.Release()
			return false
		}
		return true
	case <-ctx.Done():
		return false
	}
}

func (s ProbeSlots) Release() { <-s }
