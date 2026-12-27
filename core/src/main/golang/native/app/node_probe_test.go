package app

import "testing"

func TestNodeProbePathRequiresExactGeneration(t *testing.T) {
	ApplyTunContext(nil, nil)
	ApplyNodeProbeNetwork(nil)
	t.Cleanup(func() {
		ApplyTunContext(nil, nil)
		ApplyNodeProbeNetwork(nil)
	})
	if current, bind := ActiveNodeProbePath(); current != nil || bind != nil {
		t.Fatal("missing path accepted")
	}
	valid := true
	binds := 0
	ApplyNodeProbeNetwork(func(fd int) bool {
		if fd >= 0 {
			binds++
		}
		return valid && fd != 9
	})
	current, bind := ActiveNodeProbePath()
	if current == nil || !current() || !bind(7) || bind(9) || binds != 2 {
		t.Fatal("physical network callback not enforced")
	}
	valid = false
	if current() || bind(7) || binds != 2 {
		t.Fatal("network loss was ignored")
	}
	valid = true
	ApplyNodeProbeNetwork(func(int) bool { return true })
	if current() || bind(7) {
		t.Fatal("replaced network revived stale path")
	}
	current, bind = ActiveNodeProbePath()
	physicalCurrent, physicalBind := current, bind
	ApplyTunContext(func(fd int) bool { return fd == 8 }, nil)
	if current() || bind(7) {
		t.Fatal("physical path survived VPN transition")
	}
	current, bind = ActiveNodeProbePath()
	if !current() || !bind(8) || bind(7) {
		t.Fatal("TUN protection failure ignored")
	}
	ApplyTunContext(nil, nil)
	if current() || bind(8) {
		t.Fatal("retired TUN callback accepted")
	}
	if physicalCurrent() || physicalBind(7) {
		t.Fatal("pre-TUN physical callback revived after TUN stopped")
	}
}
