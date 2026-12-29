package config

import (
	"context"
	"errors"
	"fmt"
	"io"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"cfa/native/common"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/common/mobiletrace"
	"github.com/metacubex/mihomo/common/structure"
	C "github.com/metacubex/mihomo/constant"
	MT "github.com/metacubex/mihomo/tunnel"
)

// A tunnel tracker represents an application connection. It does not own
// the underlying Hy2 QUIC connection or the AnyTLS idle session pool.
// Keep the proxy, its group membership, metadata, ID and URL history stable.
// Only the transport used to establish new streams changes on a handoff.
type mobileTransport struct {
	outbound.ProxyAdapter
	mu             sync.Mutex
	current        *pathClient
	reopen         func() (outbound.ProxyAdapter, error)
	closed         bool
	guardQUICOpen  bool
	skipVerify     bool          // explicit unverified static node, excluding display aliases
	diagnosticKind C.AdapterType // immutable logical protocol identity
}

type pathClient struct {
	adapter outbound.ProxyAdapter
	pending map[*pathDial]struct{} // nil until the first request
	dispose bool                   // close after the last dial releases it
	opening chan struct{}          // per-client setup token, never held by a live stream
}

type pathDial struct {
	client  *pathClient
	cancel  context.CancelFunc
	opening chan struct{}
}

var errPathChanged = fmt.Errorf("physical network changed: %w", context.Canceled)
var errReopenTransport = errors.New("cannot restore proxy transport")

// A nil connection without an error is not positive diagnostic evidence.
// Do not change the adapter's actual return values here.
var errSetupResultMissing = errors.New("proxy transport returned no connection")

func (p *mobileTransport) start(ctx context.Context) (*pathDial, context.Context, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.closed {
		return nil, nil, io.ErrClosedPipe
	}
	if err := ctx.Err(); err != nil {
		return nil, nil, err
	}
	if p.current == nil {
		// A constructor does no dialing. Serialize only this node's first
		// construction, never concurrent network I/O.
		client, err := p.reopen()
		if err != nil {
			return nil, nil, errReopenTransport
		}
		if client.Type() != p.Type() || client.Name() != p.Name() || client.Addr() != p.Addr() ||
			client.ProxyInfo() != p.ProxyInfo() || client.SupportUDP() != p.SupportUDP() {
			_ = client.Close()
			return nil, nil, errReopenTransport
		}
		p.current = &pathClient{adapter: client}
	}
	// The context may have expired while waiting for the per-node lock or
	// while constructing a replacement. Keep the valid idle client, but
	// do not start any network operation for an already-canceled request.
	if err := ctx.Err(); err != nil {
		return nil, nil, err
	}
	c := p.current
	if c.pending == nil {
		c.pending = make(map[*pathDial]struct{})
		if p.guardQUICOpen {
			c.opening = make(chan struct{}, 1)
			c.opening <- struct{}{}
		}
	}
	child, cancel := context.WithCancel(ctx)
	d := &pathDial{client: c, cancel: cancel, opening: c.opening}
	c.pending[d] = struct{}{}
	return d, child, nil
}

func (p *mobileTransport) finish(d *pathDial, holder bool) bool {
	d.cancel()
	p.mu.Lock()
	c := d.client
	delete(c.pending, d)
	if holder {
		c.opening <- struct{}{}
	}
	current := p.current == c
	dispose := c.dispose && len(c.pending) == 0
	p.mu.Unlock()
	if dispose {
		_ = c.adapter.Close()
	}
	return current
}

func dialOnPath[T io.Closer](p *mobileTransport, ctx context.Context, metadata *C.Metadata,
	op setupOperation, open func(outbound.ProxyAdapter, context.Context, *C.Metadata) (T, error)) (T, error) {
	started := time.Now()
	// A clear during this already-running dial must not repopulate the
	// new diagnostic generation when it eventually returns.
	diagnostics := setupFailures.Load()
	var zero T
	d, child, err := p.start(ctx)
	if err != nil {
		diagnostics.record(p.diagnosticKind, op, err, time.Since(started))
		return zero, err
	}
	// ResolveUDP can fill DstIP on the caller's metadata. A core retry
	// reuses that pointer, so discard old-path resolution with the dial.
	before := metadata.DstIP
	// The upstream client takes the same mutex for initial and replacement
	// QUIC sessions. Guard only session/stream acquisition, never stream I/O.
	// Resolve the UDP destination outside the gate using the same adapter.
	holder := false
	if d.opening != nil {
		if op == setupUDP && !metadata.Resolved() {
			err = d.client.adapter.ResolveUDP(child, metadata)
		}
		if err == nil {
			wait := time.Now()
			select {
			case <-d.opening:
				holder = true
			case <-child.Done():
			}
			diagnostics.record(p.diagnosticKind, setupWait, child.Err(), time.Since(wait))
		}
	}
	var conn T
	if err == nil {
		err = child.Err()
	}
	if err == nil {
		startOpen := time.Now()
		conn, err = open(d.client.adapter, mobiletrace.Bind(child, diagnostics), metadata)
		if p.diagnosticKind == C.Hysteria2 {
			diagnostics.record(p.diagnosticKind, setupOpen, err, time.Since(startOpen))
		}
	}
	current := p.finish(d, holder)
	// finish cancels the child itself; inspect the original caller context.
	// An adapter may return a late success despite the caller's timeout, even
	// without a physical path change. Do not give that connection to the core.
	failure := ctx.Err()
	if failure == nil && !current {
		failure = errPathChanged
	}
	if failure != nil {
		// Never publish stale/canceled results or replay application data here.
		metadata.DstIP = before
		if any(conn) != nil {
			_ = conn.Close()
		}
		diagnostics.record(p.diagnosticKind, op, failure, time.Since(started))
		return zero, failure
	}
	// A failed UDP open may already have filled DstIP. A retry through
	// another adapter must resolve using its own network and IP preference.
	if op == setupUDP && err != nil {
		metadata.DstIP = before
	}
	diagnosticErr := err
	if diagnosticErr == nil && any(conn) == nil {
		diagnosticErr = errSetupResultMissing
	}
	diagnostics.record(p.diagnosticKind, op, diagnosticErr, time.Since(started))
	return conn, err
}

func (p *mobileTransport) DialContext(ctx context.Context, metadata *C.Metadata) (C.Conn, error) {
	return dialOnPath(p, ctx, metadata, setupTCP, outbound.ProxyAdapter.DialContext)
}

func (p *mobileTransport) ListenPacketContext(ctx context.Context, metadata *C.Metadata) (C.PacketConn, error) {
	return dialOnPath(p, ctx, metadata, setupUDP, outbound.ProxyAdapter.ListenPacketContext)
}

// Detach before cancellation. The observer never waits for a stalled dial.
// The last returning dial owns disposal if it was in use at detachment.
func (p *mobileTransport) detach(final bool) outbound.ProxyAdapter {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.closed {
		return nil
	}
	c := p.current
	if final {
		p.closed = true
		p.reopen = nil
	}
	if c == nil || (!final && c.pending == nil) {
		return nil
	}
	if !final && p.reopen == nil {
		// Plain VLESS opens a new TCP connection per dial. It only needs
		// cancellation of pending opens, not a new adapter.
		p.current = &pathClient{adapter: c.adapter}
	} else {
		c.dispose = true
		p.current = nil
	}
	for d := range c.pending {
		d.cancel()
	}
	if c.dispose && len(c.pending) == 0 {
		return c.adapter
	}
	return nil
}

func (p *mobileTransport) Close() error {
	if c := p.detach(true); c != nil {
		return c.Close()
	}
	return nil
}

type mobileTransports []*mobileTransport

type mobileProfile struct {
	clients mobileTransports
	health  *mobileHealth
}

var installedTransports atomic.Pointer[mobileProfile]

func installMobileProfile(profile *mobileProfile) {
	if old := installedTransports.Swap(profile); old != nil {
		old.health.stop(true)
	}
}

// Only run on newly parsed, unpublished static adapters. Providers own their
// own replacement lifecycle. Leave chains, custom bindings, mux and external
// credential files to the original adapter as well.
func prepareMobileTransports(rows []map[string]any, parsed map[string]C.Proxy) mobileTransports {
	var clients mobileTransports
	decoder := structure.NewDecoder(structure.Option{
		TagName: "proxy", WeaklyTypedInput: true, KeyReplacer: structure.DefaultKeyReplacer,
	})
	basic := outbound.BasicOption{TunnelForAPI: MT.Tunnel}
	for _, row := range rows {
		name, _ := row["name"].(string)
		proxy, ok := parsed[name].(*adapter.Proxy)
		if !ok || !canonicalConfigKeys(row) {
			continue
		}
		initial, ok := proxy.Adapter().(outbound.ProxyAdapter)
		if !ok {
			continue
		}
		info := initial.ProxyInfo()
		if info.ProviderName != "" || info.SMUX || info.DialerProxy != "" || info.Interface != "" || info.RoutingMark != 0 {
			continue
		}
		p := &mobileTransport{ProxyAdapter: initial, current: &pathClient{adapter: initial}, diagnosticKind: initial.Type()}
		switch initial.Type() {
		case C.AnyTLS:
			if !canonicalTransportOptions(row) {
				continue
			}
			opts := outbound.AnyTLSOption{BasicOption: basic}
			if decoder.Decode(row, &opts) != nil || opts.Certificate != "" || opts.PrivateKey != "" {
				continue
			}
			p.skipVerify = opts.SkipCertVerify && !common.IsSubscriptionHint(name)
			p.reopen = transportFactory(opts, outbound.NewAnyTLS)
		case C.Hysteria2:
			if !canonicalTransportOptions(row) {
				continue
			}
			opts := outbound.Hysteria2Option{BasicOption: basic}
			if decoder.Decode(row, &opts) != nil || opts.Certificate != "" || opts.PrivateKey != "" || opts.RealmOpts.Enable {
				continue
			}
			p.skipVerify = opts.SkipCertVerify && !common.IsSubscriptionHint(name)
			p.guardQUICOpen = opts.HandshakeTimeout <= 0
			p.reopen = transportFactory(opts, outbound.NewHysteria2)
		case C.Vless:
			if network, ok := row["network"]; ok && network != "" && network != "tcp" {
				continue
			}
		default:
			continue
		}
		proxy.ProxyAdapter = p
		clients = append(clients, p)
	}
	return clients
}

// The core tolerates case/underscore aliases. Ambiguous duplicate keys could
// decode differently on a second pass. Keep those rows entirely upstream.
func canonicalConfigKeys(row map[string]any) bool {
	for key := range row {
		if strings.Contains(key, "_") || key != strings.ToLower(key) {
			return false
		}
	}
	return true
}

// A nested option struct is decoded with the same aliases as top-level
// fields. In the absence of an exact canonical match, two differently
// spelled aliases can be visited in map iteration order by the decoder.
// Do not reconstruct stateful clients from such a row: preserve the original
// parsed adapter, including its original choice of values. VLESS does not
// reconstruct its adapter in this wrapper, so this check is only used for
// AnyTLS and Hysteria2.
func canonicalTransportOptions(value any) bool {
	switch fields := value.(type) {
	case map[string]any:
		if !canonicalConfigKeys(fields) {
			return false
		}
		for _, child := range fields {
			if !canonicalTransportOptions(child) {
				return false
			}
		}
	case map[any]any:
		for key, child := range fields {
			name, ok := key.(string)
			if !ok || strings.Contains(name, "_") || name != strings.ToLower(name) ||
				!canonicalTransportOptions(child) {
				return false
			}
		}
	case []any:
		for _, child := range fields {
			if !canonicalTransportOptions(child) {
				return false
			}
		}
	case []map[string]any:
		for _, child := range fields {
			if !canonicalTransportOptions(child) {
				return false
			}
		}
	}
	return true
}

// Keep only typed constructor options, never raw subscription rows. Use
// the same constructors and auto-close wrapper as the pinned core parser.
func transportFactory[O any, A outbound.ProxyAdapter](opts O, build func(O) (A, error)) func() (outbound.ProxyAdapter, error) {
	return func() (outbound.ProxyAdapter, error) {
		next, err := build(opts)
		if err != nil {
			return nil, errReopenTransport
		}
		return outbound.NewAutoCloseProxyAdapter(next), nil
	}
}

func (clients mobileTransports) reset() {
	var previous []outbound.ProxyAdapter
	for _, p := range clients {
		if old := p.detach(false); old != nil {
			previous = append(previous, old)
		}
	}
	closeRetiredClients(previous)
}

// A slow AnyTLS pool shutdown should not serialize every QUIC close on the
// network observer. All clients are detached before the first close and
// the observer still waits for completion before publishing the new path.
func closeRetiredClients(previous []outbound.ProxyAdapter) {
	workers := len(previous)
	if workers == 0 {
		return
	}
	if workers > 4 {
		workers = 4
	}
	stride := func(start int) {
		for i := start; i < len(previous); i += workers {
			_ = previous[i].Close()
		}
	}
	var wg sync.WaitGroup
	for i := 1; i < workers; i++ {
		wg.Add(1)
		go func(start int) { defer wg.Done(); stride(start) }(i)
	}
	stride(0)
	wg.Wait()
}

// Bind the reset to the profile active before DNS refresh. If a replacement
// profile starts in the meantime, its connections belong to a different set.
func PrepareTransportReset() func() {
	profile := installedTransports.Load()
	if profile == nil {
		return func() {}
	}
	// Fence old URLTest publications before the UI advances its path cutoff.
	profile.health.stop(false)
	return func() {
		profile.clients.reset()
		profile.health.resume()
	}
}
