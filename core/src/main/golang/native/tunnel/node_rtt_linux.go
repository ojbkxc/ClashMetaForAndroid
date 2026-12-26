//go:build linux

package tunnel

import (
	"golang.org/x/sys/unix"
	"net"
	"syscall"
)

// Android also satisfies the linux build constraint.
func nodeSocketRTT(c net.Conn) int {
	s, ok := c.(syscall.Conn)
	if !ok {
		return unknownDisplayDelay
	}
	raw, err := s.SyscallConn()
	if err != nil {
		return unknownDisplayDelay
	}
	ms := unknownDisplayDelay
	err = raw.Control(func(fd uintptr) {
		ti, e := unix.GetsockoptTCPInfo(int(fd), unix.IPPROTO_TCP, unix.TCP_INFO)
		if e != nil || ti == nil || ti.Rtt == 0 {
			return
		}
		n := (uint64(ti.Rtt) + 999) / 1000
		if n < unknownDisplayDelay {
			ms = int(n)
		}
	})
	if err != nil {
		return unknownDisplayDelay
	}
	return ms
}
