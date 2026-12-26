package optimize

import (
	"syscall"
)

// UDP socket buffer sizes tuned for QUIC-based protocols (Hysteria2, TUIC).
// Read buffer is larger because QUIC receive windows can be much larger than send windows.
const (
	udpRcvBufSize = 8388608 // 8MB — covers 5G/WiFi6 + Hysteria2 high throughput
	udpSndBufSize = 1048576 // 1MB — sufficient for most QUIC send paths
)

// applySocketOpts configures per-connection socket options.
//
// UDP (QUIC / Hysteria2 / TUIC):
//   - Large RCVBUF (8MB) and SNDBUF (1MB) for flow control throughput
//   - Do NOT force IP_PMTUDISC_DO: mihomo's quic-go/Hysteria2 performs its own
//     path MTU discovery, and forcing DF on all UDP sockets breaks/stalls on
//     mobile NAT, PPPoE, and ICMP-blackhole paths.
//   - Do NOT force IP_TOS/IPV6_TCLASS: non-zero DSCP adds a traffic fingerprint
//     and can trigger ISP throttling.
//
// TCP (VLESS / AnyTLS / Trojan / VMess / Shadowsocks):
//   - TCP_NODELAY to disable Nagle's algorithm
//   - SO_KEEPALIVE to detect dead connections early
//   - Do NOT set fixed SO_RCVBUF/SO_SNDBUF: manual sizes disable Linux TCP
//     window autotuning and severely cap high-RTT throughput.
//   - Do NOT force IP_TOS/IPV6_TCLASS: preserves normal traffic fingerprint.
func applySocketOpts(network string, c syscall.RawConn) error {
	return c.Control(func(fd uintptr) {
		fdInt := int(fd)

		switch {
		case isUDP(network):
			_ = syscall.SetsockoptInt(fdInt, syscall.SOL_SOCKET, syscall.SO_RCVBUF, udpRcvBufSize)
			_ = syscall.SetsockoptInt(fdInt, syscall.SOL_SOCKET, syscall.SO_SNDBUF, udpSndBufSize)

		case isTCP(network):
			_ = syscall.SetsockoptInt(fdInt, syscall.IPPROTO_TCP, syscall.TCP_NODELAY, 1)
			_ = syscall.SetsockoptInt(fdInt, syscall.SOL_SOCKET, syscall.SO_KEEPALIVE, 1)
		}
	})
}

func isUDP(network string) bool {
	return network == "udp" || network == "udp4" || network == "udp6"
}

func isTCP(network string) bool {
	return network == "tcp" || network == "tcp4" || network == "tcp6"
}
