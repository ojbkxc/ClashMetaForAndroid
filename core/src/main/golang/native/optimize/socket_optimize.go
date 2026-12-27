package optimize

import "syscall"

// Keep the existing generic requests bounded. Dedicated QUIC transports may
// set their own larger UDP buffers; the generic hook cannot distinguish DNS,
// UDP relay, Hysteria2 and TUIC and must not force a universal pacing/window.
const (
	udpRcvBufSize = 8 * 1024 * 1024
	udpSndBufSize = 1 * 1024 * 1024
)

type socketBuffer struct {
	option int
	request int
	effective int
}

type socketOps struct {
	get func(int, int, int) (int, error)
	set func(int, int, int, int) error
}

var kernelSocketOps = socketOps{get: syscall.GetsockoptInt, set: syscall.SetsockoptInt}

// Calibrate the actual kernel-clamped SO_*BUF sizes using a disposable,
// unconnected UDP socket. No packet is sent and no sysctl is written. Linux
// reports doubled effective sizes; do not compare these with requested bytes.
func calibrateUDPBuffers(family int) []socketBuffer {
	fd, err := syscall.Socket(family, syscall.SOCK_DGRAM|syscall.SOCK_CLOEXEC, 0)
	if err != nil {
		return nil
	}
	defer syscall.Close(fd)
	requests := []socketBuffer{
		{option: syscall.SO_RCVBUF, request: udpRcvBufSize},
		{option: syscall.SO_SNDBUF, request: udpSndBufSize},
	}
	var supported []socketBuffer
	for _, b := range requests {
		if kernelSocketOps.set(fd, syscall.SOL_SOCKET, b.option, b.request) != nil {
			continue
		}
		effective, err := kernelSocketOps.get(fd, syscall.SOL_SOCKET, b.option)
		if err != nil || effective <= 0 {
			continue
		}
		b.effective = effective
		supported = append(supported, b)
	}
	return supported
}

// Only try a raise when a freshly created socket's actual capacity is below
// the probed ceiling. Unsupported options are optional optimizations, never a
// reason to reject a usable connection. Leave larger buffers alone.
func increaseUDPBuffers(fd int, buffers []socketBuffer, ops socketOps) {
	for _, b := range buffers {
		current, err := ops.get(fd, syscall.SOL_SOCKET, b.option)
		if err != nil || current <= 0 || current >= b.effective {
			continue
		}
		if ops.set(fd, syscall.SOL_SOCKET, b.option, b.request) != nil {
			continue
		}
		// A concurrent external kernel-limit change can clamp a request below
		// the previous socket value. Attempt to restore the previous effective
		// size (Linux doubles requested buffer bytes); never force privileges.
		if actual, err := ops.get(fd, syscall.SOL_SOCKET, b.option); err == nil && actual < current {
			_ = ops.set(fd, syscall.SOL_SOCKET, b.option, (current+1)/2)
		}
	}
}

func isUDP(network string) bool {
	return network == "udp" || network == "udp4" || network == "udp6"
}

func applySocketOpts(network string, c syscall.RawConn, buffers []socketBuffer) error {
	if !isUDP(network) || len(buffers) == 0 {
		// Go already enables TCP_NODELAY on TCPConn. Mihomo configures
		// TCP keepalive, including Android's explicit disable policy. Never
		// override either in a pre-connect hook or set TCP buffer sizes.
		return nil
	}
	return c.Control(func(fd uintptr) {
		increaseUDPBuffers(int(fd), buffers, kernelSocketOps)
	})
}
