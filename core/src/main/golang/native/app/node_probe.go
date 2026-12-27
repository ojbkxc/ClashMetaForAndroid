package app

import "sync/atomic"

type nodeProbeNetwork struct {
	bind func(int) bool
}

var activeProbeNetwork atomic.Pointer[nodeProbeNetwork]
var probePathGeneration atomic.Uint64

// This callback is never a default application socket hook. It applies only
// to explicit, user-requested node probes in proxy-only mode.
func ApplyNodeProbeNetwork(bind func(int) bool) {
	probePathGeneration.Add(1)
	if bind == nil {
		activeProbeNetwork.Store(nil)
		return
	}
	activeProbeNetwork.Store(&nodeProbeNetwork{bind: bind})
}

// Capture the exact currently authorized path. A probe must bind its sockets
// before dialing and discard results whenever the path generation changes.
func ActiveNodeProbePath() (current func() bool, bind func(int) bool) {
	generation := probePathGeneration.Load()
	if tun := activeTun.Load(); tun != nil {
		current = func() bool { return activeTun.Load() == tun && probePathGeneration.Load() == generation }
		bind = func(fd int) bool { return current() && tun.mark(fd) && current() }
		return
	}
	if physical := activeProbeNetwork.Load(); physical != nil {
		current = func() bool {
			valid := func() bool {
				return activeTun.Load() == nil && activeProbeNetwork.Load() == physical && probePathGeneration.Load() == generation
			}
			return valid() && physical.bind(-1) && valid()
		}
		bind = func(fd int) bool { return current() && physical.bind(fd) && current() }
		return
	}
	return nil, nil
}
