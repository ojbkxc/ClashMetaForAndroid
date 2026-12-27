package app

import "testing"

func TestSocketProtectionAndGeneration(t *testing.T) {
	ApplyTunContext(nil, nil)
	t.Cleanup(func() { ApplyTunContext(nil, nil) })
	if ActiveTunGuard() != nil || !MarkSocket(7) {
		t.Fatal("proxy-only mode permits normal dial but does not prove a direct RTT")
	}
	ApplyTunContext(func(fd int) bool { return fd == 7 }, nil)
	first := ActiveTunGuard()
	if first == nil || !first() || !MarkSocket(7) || MarkSocket(8) {
		t.Fatal("active VPN must propagate actual per-socket protection")
	}
	ApplyTunContext(func(int) bool { return true }, nil)
	if first() || ActiveTunGuard() == nil {
		t.Fatal("a replacement VPN cannot validate an old measurement")
	}
	last := ActiveTunGuard()
	ApplyTunContext(nil, nil)
	if last() || ActiveTunGuard() != nil {
		t.Fatal("stopped VPN still authorizes a direct measurement")
	}
}
