package tunnel

import (
	"encoding/json"
	"context"
	"fmt"
	"io"
	"net"
	"runtime"
	"strconv"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	"github.com/metacubex/mihomo/component/dialer"
	C "github.com/metacubex/mihomo/constant"
)

func delayAt(b *nodeBatch, p C.Proxy, now time.Time) int {
	ms, _, _, _ := b.state(p, now, b.scope(nil))
	return ms
}
func (b *nodeBatch) run(ps []C.Proxy, probe func(context.Context, C.Proxy, nodeTarget) int) {
	_ = b.runScoped(ps, b.scope(nil), probe)
}
func sampleProxy(addr string, kind C.AdapterType) C.Proxy {
	return adapter.NewProxy(outbound.NewBase(outbound.BaseOption{Name: "test", Addr: addr, Type: kind}))
}

func TestNodeTransports(t *testing.T) {
	for _, tt := range []struct {
		typ     string
		kind    C.AdapterType
		network any
		want    bool
	}{
		{"vless", C.Vless, nil, true}, {"vless", C.Vless, "grpc", true}, {"vless", C.Vless, "h2", true}, {"vless", C.Vless, "ws", true},
		{"vless", C.Vless, "xhttp", false}, {"vless", C.Vless, 123, false}, {"vless", C.Vless, "quic", false},
		{"anytls", C.AnyTLS, nil, true}, {"hysteria2", C.Hysteria2, nil, true}, {"vless", C.Hysteria2, nil, false},
	} {
		row := map[string]any{"type": tt.typ}
		if tt.network != nil {
			row["network"] = tt.network
		}
		p := sampleProxy("127.0.0.1:443", tt.kind)
		if _, got := directNodeTarget(row, p); got != tt.want {
			t.Errorf("%v: got %t", tt, got)
		}
	}
	for _, raw := range []map[string]any{
		{"name": "x", "type": "vless", "network": "ws", "dialer-proxy": "chain"},
		{"name": "x", "type": "vless", "network": "ws", "routing-mark": 82},
		{"name": "x", "type": "vless", "network": "ws", "interface-name": "wlan0"},
		{"name": "x", "type": "vless", "Network": "xhttp"},
		{"name": "x", "type": "vless", "Network": "xhttp", "network": "ws"},
	} {
		// Real parser for DNS, routing and dialer options, without contacting a provider.
		fixture := map[string]any{"type": "vless", "name": "x", "server": "127.0.0.1", "port": 443, "uuid": "11111111-1111-4111-8111-111111111111", "network": "ws"}
		for _, key := range []string{"dialer-proxy", "routing-mark", "interface-name"} {
			if value, ok := raw[key]; ok {
				fixture[key] = value
			}
		}
		p, err := adapter.ParseProxy(fixture)
		if err != nil {
			t.Fatal(err)
		}
		if _, ok := directNodeTarget(raw, p); ok {
			t.Errorf("accepted restricted or ambiguous fixture")
		}
	}
}

func TestNodeSnapshotAndNoURLFallback(t *testing.T) {
	p := sampleProxy("127.0.0.1:443", C.Vless)
	other := sampleProxy("127.0.0.1:443", C.Vless) // same name, endpoint; different instance.
	row := map[string]any{"name": "test", "type": "vless", "network": "ws"}
	ConfigureNodeMeasurements([]map[string]any{row}, map[string]C.Proxy{"test": p}, nil, nil)
	defer ConfigureNodeMeasurements(nil, nil, nil, nil)
	count := 0
	nodes.run([]C.Proxy{p, p, other}, func(context.Context, C.Proxy, nodeTarget) int { count++; return 13 })
	if count != 1 {
		t.Fatalf("probed %d", count)
	}
	now := time.Now()
	if delayAt(&nodes, p, now) != 13 || delayAt(&nodes, other, now) != unknownDisplayDelay || delayAt(&nodes, p, now.Add(displayDelayMaxAge+time.Second)) != unknownDisplayDelay {
		t.Fatal("cross-instance/expired cache")
	}
	rows := convertProxies([]C.Proxy{p}, nil, "", func() time.Time { return now }, nodes.scope(nil))
	if rows[0].Delay != unknownDisplayDelay || rows[0].NodeDelay != 13 || rows[0].NodeDelayKind != "tcp" {
		t.Fatalf("URL and node results mixed: %+v", rows[0])
	}
	InvalidateNodeDelays()
	if delayAt(&nodes, p, now) != unknownDisplayDelay {
		t.Fatal("survived network change")
	}
	ConfigureNodeMeasurements(nil, nil, nil, nil)
	nodes.run([]C.Proxy{p}, func(context.Context, C.Proxy, nodeTarget) int { t.Error("probed unloaded node"); return 1 })
}

func TestNodeBatchCancelThrottleAndBound(t *testing.T) {
	b := &nodeBatch{eligible: map[C.Proxy]nodeTarget{}, samples: map[C.Proxy]nodeReading{}}
	var list []C.Proxy
	for i := 1; i <= nodeBatchLimit+8; i++ {
		p := sampleProxy(net.JoinHostPort("127.0.0.1", strconv.Itoa(i)), C.AnyTLS)
		b.eligible[p] = nodeTarget{kind: "tcp"}
		list = append(list, p)
	}
	var n, active, peak int
	var mu sync.Mutex
	probe := func(ctx context.Context, p C.Proxy, _ nodeTarget) int {
		if _, ok := ctx.Deadline(); !ok {
			t.Error("unbounded probe")
		}
		mu.Lock()
		n++
		active++
		if active > peak {
			peak = active
		}
		mu.Unlock()
		time.Sleep(time.Millisecond)
		mu.Lock()
		active--
		mu.Unlock()
		return 30
	}
	b.run(list, probe)
	if n != nodeBatchLimit || peak > nodeWorkers {
		t.Fatal(n, peak)
	}
	b.run(list, probe)
	if n != len(list) {
		t.Fatal("starved or duplicated", n)
	}
	b.mu.Lock()
	b.invalidate()
	b.mu.Unlock()
	start := make(chan struct{})
	done := make(chan struct{})
	go func() {
		b.run(list[:1], func(ctx context.Context, _ C.Proxy, _ nodeTarget) int { close(start); <-ctx.Done(); return 90 })
		close(done)
	}()
	select {
	case <-start:
	case <-time.After(2 * time.Second):
		t.Fatal("start timeout")
	}
	b.run(list[:1], func(context.Context, C.Proxy, nodeTarget) int { t.Error("duplicate batch"); return 3 })
	b.mu.Lock()
	b.invalidate()
	b.mu.Unlock()
	select {
	case <-done:
	case <-time.After(2 * time.Second):
		t.Fatal("cancel timeout")
	}
	if delayAt(b, list[0], time.Now()) != unknownDisplayDelay {
		t.Fatal("late result after invalidation")
	}
}

func TestNodeLoopbackTCPNoApplicationPayload(t *testing.T) {
	if runtime.GOOS != "linux" && runtime.GOOS != "android" {
		t.Skip("Linux TCP_INFO")
	}
	l, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	done := make(chan error, 1)
	go func() {
		c, err := l.Accept()
		if err != nil {
			done <- err
			return
		}
		defer c.Close()
		_ = c.SetReadDeadline(time.Now().Add(2 * time.Second))
		var buf [8]byte
		n, err := c.Read(buf[:])
		if n != 0 || err == nil || err != io.EOF {
			done <- fmt.Errorf("expected close with zero payload, got %d, %v", n, err)
			return
		}
		done <- nil
	}()
	old := dialer.DefaultSocketHook
	defer func() { dialer.DefaultSocketHook = old }()
	hooks := 0
	dialer.DefaultSocketHook = func(_ string, _ string, _ syscall.RawConn) error { hooks++; return nil }
	p := sampleProxy(l.Addr().String(), C.Vless)
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	got := measureNode(ctx, p, nodeTarget{kind: "tcp"})
	if got <= 0 || got >= unknownDisplayDelay || hooks == 0 {
		t.Fatalf("RTT %d hooks %d", got, hooks)
	}
	if err := <-done; err != nil {
		t.Fatal(err)
	}
	dialer.DefaultSocketHook = nil
	if got := measureNode(ctx, p, nodeTarget{kind: "tcp"}); got != unknownDisplayDelay {
		t.Fatal("missing protection hook")
	}
}


// Node UUID is exact instance identity, not the display name or endpoint.
func TestFastNodeIDMatchesAdapterSerialization(t *testing.T) {
	a := sampleProxy("127.0.0.1:443", C.AnyTLS)
	b := sampleProxy("127.0.0.1:443", C.AnyTLS)
	raw, err := a.Adapter().MarshalJSON()
	if err != nil {
		t.Fatal(err)
	}
	var v struct {
		ID string `json:"id"`
	}
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}
	if id := nodeID(a); len(id) != 36 || id != v.ID || id == nodeID(b) {
		t.Fatalf("identity mismatch")
	}
}

// URL health checks publish completion time, so a request begun on a stale
// path may appear newer than the handoff. Quarantine only the UI history.
func TestLateManualRouteHealthIsNotFreshAfterHandoff(t *testing.T) {
	b := &nodeBatch{}
	one := b.beginRouteHealth()
	two := b.beginRouteHealth()
	before := b.scope(nil)
	if !b.routeHistoryCurrent(before) {
		t.Fatal("current-generation checks must not hide current history")
	}

	switchAt := time.Now()
	b.mu.Lock()
	b.pathSince = switchAt
	b.invalidate()
	b.mu.Unlock()
	during := b.scope(nil)
	if b.routeHistoryCurrent(before) || b.routeHistoryCurrent(during) {
		t.Fatal("old in-flight route checks must not publish across handoff")
	}

	finishedOne := switchAt.Add(time.Second)
	b.finishRouteHealth(one, finishedOne)
	if b.routeHistoryCurrent(b.scope(nil)) {
		t.Fatal("first completion must not clear the other stale check")
	}

	finishedTwo := switchAt.Add(2 * time.Second)
	b.finishRouteHealth(two, finishedTwo)
	after := b.scope(nil)
	if !b.routeHistoryCurrent(after) || b.routeHistoryCurrent(during) {
		t.Fatal("late history cutoff must advance for entirely drained checks")
	}
	history := map[string]C.ProxyState{"url": {Alive: true, History: []C.DelayHistory{
		{Time: finishedTwo, Delay: 32},
	}}}
	if ms, ttl := routeDelayReading(history, "url", finishedTwo, after.pathSince); ms != unknownDisplayDelay || ttl != 0 {
		t.Fatal("accepted late stale-path sample", ms, ttl)
	}
	history["url"].History[0].Time = finishedTwo.Add(time.Millisecond)
	if ms, ttl := routeDelayReading(history, "url", finishedTwo.Add(time.Second), after.pathSince); ms != 32 || ttl <= 0 {
		t.Fatal("discarded post-drain sample", ms, ttl)
	}
}
