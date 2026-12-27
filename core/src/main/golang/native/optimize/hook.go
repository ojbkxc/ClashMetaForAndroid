package optimize

import (
	"syscall"

	"github.com/metacubex/mihomo/component/dialer"
)

// SetupSocketHook chains optional socket tuning after the existing network
// protection hook. Probe capabilities once with local unconnected UDP sockets.
// Must be called before active network traffic; failed protection still fails
// closed and no probe-specific network hook is modified.
func SetupSocketHook() {
	ipv4 := calibrateUDPBuffers(syscall.AF_INET)
	ipv6 := calibrateUDPBuffers(syscall.AF_INET6)
	original := dialer.DefaultSocketHook
	dialer.DefaultSocketHook = func(network, address string, c syscall.RawConn) error {
		if original != nil {
			if err := original(network, address, c); err != nil {
				return err
			}
		}
		switch network {
		case "udp4":
			return applySocketOpts(network, c, ipv4)
		case "udp6":
			return applySocketOpts(network, c, ipv6)
		default:
			// Control normally reports udp4/udp6. An unknown address family
			// cannot be assigned a calibrated size; keep kernel defaults.
			return nil
		}
	}
}
