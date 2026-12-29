package common

import (
	"net"
	"strings"

	C "github.com/metacubex/mihomo/constant"
)

// SpreadProbeHosts reorders a private work list only. Each block of six
// chooses as many distinct server names as possible, without resolving them
// or changing which proxies are tested. Website tests keep their protocol
// slots. This is a dispatch order, not a barrier between blocks.
func SpreadProbeHosts(order []C.Proxy, keepProtocol bool) {
	if len(order) < 2 {
		return
	}
	type entry struct {
		proxy C.Proxy
		host  string
		used  bool
	}
	pool := make([]entry, len(order))
	for i, p := range order {
		host, _, err := net.SplitHostPort(p.Addr())
		if err != nil || host == "" {
			return
		}
		pool[i] = entry{proxy: p, host: strings.ToLower(strings.TrimSuffix(host, "."))}
	}
	for len(order) > 0 {
		n := len(order)
		if n > ProbeWorkers {
			n = ProbeWorkers
		}
		owners := make(map[string]int, n)
		var selected [ProbeWorkers]int
		matches := func(slot int, e entry) bool {
			return !e.used && (!keepProtocol || e.proxy.Type() == order[slot].Type())
		}
		// Prefer a free host. Reassign a previous slot only if a more
		// constrained protocol needs that host. Depth is bounded by six.
		var assign func(int, map[string]bool) bool
		assign = func(slot int, visited map[string]bool) bool {
			for pass := 0; pass < 2; pass++ {
				for i, e := range pool {
					if !matches(slot, e) || visited[e.host] {
						continue
					}
					prev, taken := owners[e.host]
					if taken != (pass == 1) {
						continue
					}
					visited[e.host] = true
					if !taken || assign(prev, visited) {
						owners[e.host] = slot
						selected[slot] = i
						return true
					}
				}
			}
			return false
		}
		for slot := 0; slot < n; slot++ {
			selected[slot] = -1
			assign(slot, make(map[string]bool, n))
		}
		for _, i := range selected[:n] {
			if i >= 0 {
				pool[i].used = true
			}
		}
		for slot, i := range selected[:n] {
			if i < 0 {
				for j, e := range pool {
					if matches(slot, e) {
						i = j
						pool[j].used = true
						break
					}
				}
			}
			order[slot] = pool[i].proxy
		}
		order = order[n:]
	}
}
