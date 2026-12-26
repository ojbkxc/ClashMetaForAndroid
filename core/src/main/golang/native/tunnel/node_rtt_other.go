//go:build !linux

package tunnel

import "net"

func nodeSocketRTT(net.Conn) int { return unknownDisplayDelay }
