package config

import (
	"fmt"
	"net"
	"slices"
	"testing"

	"cfa/native/common"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
	C "github.com/metacubex/mihomo/constant"
)

func TestMixedMobileOrderAcrossSevenHosts(t *testing.T) {
	var list []C.Proxy
	add := func(kind C.AdapterType, hosts string) {
		for _, h := range hosts {
			name := fmt.Sprint(len(list))
			list = append(list, adapter.NewProxy(outbound.NewBase(outbound.BaseOption{Name: name, Type: kind, Addr: fmt.Sprintf("%c.invalid:%d", h, 1000+len(list))})))
		}
	}
	// 4 + 11 + 4 nodes, with only seven distinct server names.
	add(C.AnyTLS, "abcd")
	add(C.Hysteria2, "aaeeffggbbc")
	add(C.Vless, "aefc")
	saved := slices.Clone(list)
	sorted := mobileCheckOrder(list)
	if !slices.Equal(saved, list) {
		t.Fatal("authored order changed")
	}
	check := func(order []C.Proxy) {
		seen := map[C.Proxy]bool{}
		hosts := map[string]bool{}
		for i, p := range order {
			if !slices.Contains(saved, p) || seen[p] {
				t.Fatal("wrong proxy or duplicate")
			}
			seen[p] = true
			if i < 6 {
				host, _, _ := net.SplitHostPort(p.Addr())
				hosts[host] = true
			}
		}
		if len(hosts) != 6 || len(seen) != len(list) {
			t.Fatalf("hosts=%d nodes=%d", len(hosts), len(seen))
		}
	}
	check(sorted)
	var initial [3]int
	streak := 0
	for i, p := range sorted {
		if i < 6 {
			initial[setupProtocol(p.Type())]++
		}
		if p.Type() == C.Hysteria2 {
			streak++
		} else {
			streak = 0
		}
		if streak > 3 {
			t.Fatal("long Hy2 tail")
		}
	}
	if initial != [3]int{2, 2, 2} {
		t.Fatal(initial)
	}
	direct := slices.Clone(list)
	common.SpreadProbeHosts(direct, false)
	check(direct)
}

func TestSmallAndSingleHostWorklists(t *testing.T) {
	for n := 1; n <= 64; n++ {
		var list []C.Proxy
		for i := 0; i < n; i++ {
			kind := []C.AdapterType{C.AnyTLS, C.Vless, C.Hysteria2}[i%3]
			list = append(list, adapter.NewProxy(outbound.NewBase(outbound.BaseOption{Name: fmt.Sprint(i), Type: kind, Addr: "fixture.invalid:443"})))
		}
		order := mobileCheckOrder(list)
		if len(order) != n {
			t.Fatal(n)
		}
		for _, p := range list {
			if !slices.Contains(order, p) {
				t.Fatal("missing row", n)
			}
		}
	}
}
