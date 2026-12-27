package tunnel

import (
	"context"
	"errors"
	"net"
	"net/netip"
	"syscall"

	"cfa/native/platform"

	"github.com/metacubex/mihomo/component/dialer"
)

// Applies to explicit probe sockets only. A captured callback is bound to an
// exact generation and is required to succeed before the kernel sends data.
type probeSocketPath struct {
	current func() bool
	bind    func(int) bool
}

var errProbeProtection = errors.New("node probe network unavailable")

func (p *probeSocketPath) control(_ string, _ string, c syscall.RawConn) error {
	if !p.current() || platform.ShouldBlockConnection() {
		return errProbeProtection
	}
	var success bool
	if err := c.Control(func(fd uintptr) { success = p.bind(int(fd)) }); err != nil {
		return err
	}
	if !success || !p.current() {
		return errProbeProtection
	}
	return nil
}

func (p *probeSocketPath) dialContext(ctx context.Context, network, address string, opts []dialer.Option) (net.Conn, error) {
	// NetDialerFunc prevents the general dialer replacing this per-probe
	// control function. Keep Mihomo resolution and address-family selection.
	return dialer.DialContext(ctx, network, address, append(opts, dialer.WithNetDialer(dialer.NetDialerFunc(func(ctx context.Context, network, address string) (net.Conn, error) {
		d := net.Dialer{Control: p.control}
		return d.DialContext(ctx, network, address)
	})))...)
}

func (p *probeSocketPath) ListenPacket(ctx context.Context, network, address string, remote netip.AddrPort) (net.PacketConn, error) {
	if !p.current() {
		return nil, errProbeProtection
	}
	if network == "udp" {
		if remote.Addr().Unmap().Is4() {
			network = "udp4"
		} else {
			network = "udp6"
		}
	}
	lc := net.ListenConfig{Control: p.control}
	return lc.ListenPacket(ctx, network, address)
}
