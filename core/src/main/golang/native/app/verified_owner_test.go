package app

import (
	"net"
	"testing"
)

func TestVerifiedAppUidRequiresModernUnretiredIdentityGuard(t *testing.T) {
	oldVersion := PlatformVersion()
	defer ApplyPlatformVersion(oldVersion)
	defer ApplyTunContext(nil, nil)
	ApplyTunContext(nil, nil)
	src := &net.TCPAddr{IP: net.IPv4(192, 0, 2, 1), Port: 12345}
	dst := &net.TCPAddr{IP: net.IPv4(192, 0, 2, 2), Port: 443}
	ApplyPlatformVersion(35)
	read := func() int { return QueryVerifiedAppOwnerUid(src, dst, "profile", "generation") }
	if read() != -1 {
		t.Fatal("missing verified TUN guard accepted")
	}
	calls := 0
	legacy := func(int, string, string) int { t.Fatal("legacy UID fallback used"); return 10001 }
	ApplyTunContext(func(int) bool { return true }, legacy, func(proto int, source, target, profile, rev string) int {
		calls++
		if proto != 6 || source != src.String() || target != dst.String() || profile != "profile" || rev != "generation" {
			t.Fatal("identity callback lost input")
		}
		return 10001
	})
	ApplyPlatformVersion(28)
	if read() != -1 || calls != 0 {
		t.Fatal("legacy Android was permitted")
	}
	ApplyPlatformVersion(35)
	if read() != 10001 || calls != 1 {
		t.Fatal("verified guard did not return UID")
	}
	ApplyTunContext(func(int) bool { return true }, legacy, func(int, string, string, string, string) int {
		ApplyTunContext(nil, nil)
		return 10001
	})
	if read() != -1 {
		t.Fatal("late retired owner result was accepted")
	}
}
