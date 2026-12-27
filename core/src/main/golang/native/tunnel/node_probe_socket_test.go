package tunnel

import (
	"context"
	"net"
	"net/netip"
	"sync/atomic"
	"testing"
	"time"
)

func TestProbeSocketControlFailsClosed(t *testing.T) {
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	var valid atomic.Bool
	var allow atomic.Bool
	var binds atomic.Int32
	valid.Store(true)
	p := &probeSocketPath{
		current: valid.Load,
		bind: func(int) bool {
			binds.Add(1)
			return allow.Load()
		},
	}
	if c, err := p.dialContext(ctx, "tcp4", listener.Addr().String(), nil); err == nil {
		c.Close()
		t.Fatal("rejected physical path connected TCP")
	}
	if c, err := p.ListenPacket(ctx, "udp", "", netip.MustParseAddrPort("127.0.0.1:443")); err == nil {
		c.Close()
		t.Fatal("rejected physical path opened UDP")
	}
	if binds.Load() != 2 {
		t.Fatal("expected both TCP and UDP to enforce binding", binds.Load())
	}
	allow.Store(true)
	c, err := p.dialContext(ctx, "tcp4", listener.Addr().String(), nil)
	if err != nil {
		t.Fatal(err)
	}
	c.Close()
	pc, err := p.ListenPacket(ctx, "udp", "", netip.MustParseAddrPort("127.0.0.1:443"))
	if err != nil {
		t.Fatal(err)
	}
	pc.Close()
	valid.Store(false)
	if c, err := p.dialContext(ctx, "tcp4", listener.Addr().String(), nil); err == nil {
		c.Close()
		t.Fatal("stale path accepted")
	}
	if binds.Load() != 4 {
		t.Fatal("stale path attempted binding", binds.Load())
	}
}
