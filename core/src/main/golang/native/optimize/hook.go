package optimize

import (
	"syscall"

	"github.com/metacubex/mihomo/component/dialer"
)

// SetupSocketHook chains socket-level optimizations into the dialer's
// DefaultSocketHook while preserving the existing hook (CMFA socket protection).
// Must be called before any connections are dialed.
func SetupSocketHook() {
	original := dialer.DefaultSocketHook
	dialer.DefaultSocketHook = func(network, address string, c syscall.RawConn) error {
		if original != nil {
			if err := original(network, address, c); err != nil {
				return err
			}
		}
		return applySocketOpts(network, c)
	}
}
