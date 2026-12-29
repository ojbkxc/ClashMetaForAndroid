package app

import (
	"net"
	"sync/atomic"
	"syscall"

	"cfa/native/platform"
)

type tunCallbacks struct {
	mark          func(int) bool
	query         func(int, string, string) int
	verifiedOwner func(int, string, string, string, string) int
}

var activeTun atomic.Pointer[tunCallbacks]

// Proxy-only routing does not require our own VPN exclusion. For an active
// VPN, never continue a dial whose Android protect() call actually failed.
func MarkSocket(fd int) bool {
	t := activeTun.Load()
	return t == nil || t.mark(fd)
}

// A direct measurement needs positive evidence that the same Android VPN
// owned the socket exclusion throughout the measurement. Unlike an ordinary
// proxy-only dial, no callback does not prove a direct physical path.
func ActiveTunGuard() func() bool {
	t := activeTun.Load()
	if t == nil {
		return nil
	}
	return func() bool { return activeTun.Load() == t }
}

func QuerySocketUid(source, target net.Addr) int {
	var protocol int

	switch source.Network() {
	case "udp", "udp4", "udp6":
		protocol = syscall.IPPROTO_UDP
	case "tcp", "tcp4", "tcp6":
		protocol = syscall.IPPROTO_TCP
	default:
		return -1
	}

	if PlatformVersion() < 29 {
		return platform.QuerySocketUidFromProcFs(source, target)
	}

	t := activeTun.Load()
	if t == nil || t.query == nil {
		return -1
	}
	return t.query(protocol, source.String(), target.String())
}

// Dedicated application route identity. No procfs fallback or shared-label
// interpretation; a retired or missing Android guard always fails closed.
func VerifiedAppOwnerAvailable() bool {
	t := activeTun.Load()
	return PlatformVersion() >= 29 && t != nil && t.verifiedOwner != nil
}

func QueryVerifiedAppOwnerUid(source, target net.Addr, profileID, revision string) int {
	if source == nil || target == nil || PlatformVersion() < 29 {
		return -1
	}
	var protocol int
	switch source.Network() {
	case "udp", "udp4", "udp6":
		protocol = syscall.IPPROTO_UDP
	case "tcp", "tcp4", "tcp6":
		protocol = syscall.IPPROTO_TCP
	default:
		return -1
	}
	t := activeTun.Load()
	if t == nil || t.verifiedOwner == nil {
		return -1
	}
	uid := t.verifiedOwner(protocol, source.String(), target.String(), profileID, revision)
	if activeTun.Load() != t || uid <= 0 {
		return -1
	}
	return uid
}

func ApplyTunContext(markSocket func(fd int) bool, querySocketUid func(int, string, string) int, verified ...func(int, string, string, string, string) int) {
	probePathGeneration.Add(1)
	if markSocket == nil {
		activeTun.Store(nil)
		return
	}
	var owner func(int, string, string, string, string) int
	if len(verified) > 0 {
		owner = verified[0]
	}
	activeTun.Store(&tunCallbacks{mark: markSocket, query: querySocketUid, verifiedOwner: owner})
}
