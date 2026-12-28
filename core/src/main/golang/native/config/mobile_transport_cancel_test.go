package config

import (
	"context"
	"errors"
	"net/netip"
	"sync/atomic"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter/outbound"
	C "github.com/metacubex/mihomo/constant"
)

func TestTransportIgnoresLateSuccessAfterCallerCancellation(t *testing.T) {
	for _, udp := range []bool{false, true} {
		name := "tcp"
		if udp { name = "udp" }
		t.Run(name, func(t *testing.T) {
			started := make(chan struct{})
			release := make(chan struct{})
			base := outbound.NewBase(outbound.BaseOption{Name: "fixture", Type: C.AnyTLS})
			transport := &fixtureTransport{Base: base, onDial: func(ctx context.Context) {
				close(started)
				<-release // fixture intentionally ignores the canceled context
			}}
			p := &mobileTransport{ProxyAdapter: transport, current: &pathClient{adapter: transport}}
			defer p.Close()
			ctx, cancel := context.WithCancel(context.Background())
			defer cancel()
			target := &C.Metadata{}
			initialIP := netip.MustParseAddr("192.0.2.33")
			target.DstIP = initialIP
			done := make(chan error, 1)
			go func() {
				if udp {
					c, err := p.ListenPacketContext(ctx, target)
					if c != nil { t.Error("returned canceled datagram setup") }
					done <- err
				} else {
					c, err := p.DialContext(ctx, target)
					if c != nil { t.Error("returned canceled stream setup") }
					done <- err
				}
			}()
			select {
			case <-started:
			case <-time.After(5 * time.Second):
				t.Fatal("dial never started")
			}
			cancel()
			close(release)
			select {
			case err := <-done:
				if !errors.Is(err, context.Canceled) {
					t.Fatalf("caller cancellation ignored: %v", err)
				}
			case <-time.After(5 * time.Second):
				t.Fatal("dial did not finish")
			}
			if target.DstIP != initialIP || transport.closes.Load() != 0 {
				t.Fatal("cancelled dial changed destination or retired healthy client")
			}
			if udp {
				if transport.packets.closes.Load() != 1 { t.Fatal("late packet connection leaked") }
			} else if transport.stream.closes.Load() != 1 { t.Fatal("late stream leaked") }
		})
	}
}

func TestCanceledDuringReopenDoesNotDial(t *testing.T) {
	base := outbound.NewBase(outbound.BaseOption{Name: "fixture", Type: C.AnyTLS})
	original := &fixtureTransport{Base: base}
	var dials, builds atomic.Int32
	fresh := &fixtureTransport{Base: base, onDial: func(context.Context) { dials.Add(1) }}
	started := make(chan struct{})
	release := make(chan struct{})
	p := &mobileTransport{ProxyAdapter: original, reopen: func() (outbound.ProxyAdapter, error) {
		builds.Add(1)
		close(started)
		<-release
		return fresh, nil
	}}
	defer p.Close()
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	done := make(chan error, 1)
	go func() {
		c, err := p.DialContext(ctx, &C.Metadata{})
		if c != nil { t.Error("canceled reopen returned connection") }
		done <- err
	}()
	select {
	case <-started:
	case <-time.After(5 * time.Second):
		t.Fatal("constructor never started")
	}
	cancel()
	close(release)
	select {
	case err := <-done:
		if !errors.Is(err, context.Canceled) { t.Fatal("reopen ignored cancellation") }
	case <-time.After(5 * time.Second):
		t.Fatal("constructor did not finish")
	}
	if dials.Load() != 0 || builds.Load() != 1 {
		t.Fatal("network setup attempted for already canceled request")
	}
	// A separate, live caller can use the replacement; no replay, close
	// or needless rebuild of that client was triggered by cancellation.
	conn, err := p.DialContext(context.Background(), &C.Metadata{})
	if err != nil || conn != &fresh.stream || builds.Load() != 1 || dials.Load() != 1 {
		t.Fatal("replacement client not available to new caller")
	}
}

// The adapter can return a successful object after its setup context expires.
// This must be reported as the caller's deadline, not as a working link.
func TestTransportRejectsSuccessAfterCallerDeadline(t *testing.T) {
	base := outbound.NewBase(outbound.BaseOption{Name: "fixture", Type: C.AnyTLS})
	transport := &fixtureTransport{Base: base, onDial: func(ctx context.Context) {
		<-ctx.Done()
	}}
	p := &mobileTransport{ProxyAdapter: transport, current: &pathClient{adapter: transport}}
	defer p.Close()
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	c, err := p.DialContext(ctx, &C.Metadata{})
	if c != nil || !errors.Is(err, context.DeadlineExceeded) || transport.stream.closes.Load() != 1 {
		t.Fatal("late success was not discarded at deadline")
	}
}
