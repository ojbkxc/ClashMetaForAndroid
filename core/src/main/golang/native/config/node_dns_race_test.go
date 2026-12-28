package config

import (
	"context"
	"errors"
	"net"
	"net/netip"
	"sync/atomic"
	"testing"
	"time"

	"github.com/metacubex/mihomo/component/resolver"
	"github.com/metacubex/mihomo/dns"
	D "github.com/miekg/dns"
)

// Only UDP loopback is used. Both resolvers receive the original query.
// The second waits until the first reply is on the wire.
func testNodeDNS(t *testing.T, reply func(*D.Msg), wait, sent chan struct{}) (dns.NameServer, *atomic.Int32) {
	t.Helper()
	conn, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	counter := new(atomic.Int32)
	server := &D.Server{PacketConn: conn, Handler: D.HandlerFunc(func(w D.ResponseWriter, query *D.Msg) {
		n := counter.Add(1)
		if wait != nil {
			select {
			case <-wait:
			case <-time.After(time.Second):
				return
			}
			time.Sleep(25 * time.Millisecond)
		}
		msg := new(D.Msg)
		msg.SetReply(query)
		reply(msg)
		_ = w.WriteMsg(msg)
		if sent != nil && n == 1 {
			close(sent)
		}
	})}
	done := make(chan struct{})
	go func() { defer close(done); _ = server.ActivateAndServe() }()
	t.Cleanup(func() { _ = server.Shutdown(); _ = conn.Close(); <-done })
	return dns.NameServer{Net: "udp", Addr: conn.LocalAddr().String()}, counter
}

func TestProxyServerAddressLookupRace(t *testing.T) {
	positive := func(msg *D.Msg) {
		msg.Answer = []D.RR{&D.A{Hdr: D.RR_Header{Name: msg.Question[0].Name, Rrtype: D.TypeA, Class: D.ClassINET, Ttl: 60}, A: net.IPv4(192, 0, 2, 12)}}
	}
	empty := func(*D.Msg) {}
	for _, tc := range []struct {
		name          string
		first, second func(*D.Msg)
		wantIP        bool
	}{
		{"empty-then-address", empty, positive, true},
		{"both-empty", empty, empty, false},
		{"nxdomain", func(r *D.Msg) { r.Rcode = D.RcodeNameError }, positive, false},
		{"authoritative", func(r *D.Msg) { r.Authoritative = true }, positive, false},
		{"authenticated", func(r *D.Msg) { r.AuthenticatedData = true }, positive, false},
		{"authority-record", func(r *D.Msg) {
			r.Ns = []D.RR{&D.SOA{Hdr: D.RR_Header{Name: "invalid.", Rrtype: D.TypeSOA, Class: D.ClassINET}, Ns: "ns.invalid.", Mbox: "mail.invalid."}}
		}, positive, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			firstSent := make(chan struct{})
			a, an := testNodeDNS(t, tc.first, nil, firstSent)
			b, bn := testNodeDNS(t, tc.second, firstSent, nil)
			resolvers := dns.NewResolver(dns.Config{ProxyServer: []dns.NameServer{a, b}})
			ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
			defer cancel()
			ips, err := resolvers.ProxyResolver.LookupIPv4(ctx, "fixture.invalid")
			if tc.wantIP {
				if err != nil || len(ips) != 1 || ips[0] != netip.MustParseAddr("192.0.2.12") {
					t.Fatalf("valid parallel result lost: %v %v", ips, err)
				}
				_, _ = resolvers.ProxyResolver.LookupIPv4(ctx, "fixture.invalid")
				if an.Load() != 1 || bn.Load() != 1 {
					t.Fatal("unexpected retry or missed cache hit")
				}
			} else if !errors.Is(err, resolver.ErrIPNotFound) || len(ips) != 0 {
				t.Fatalf("negative reply changed: %v %v", ips, err)
			}
		})
	}
}

func TestWebsiteDNSKeepsOriginalRace(t *testing.T) {
	firstSent := make(chan struct{})
	a, _ := testNodeDNS(t, func(*D.Msg) {}, nil, firstSent)
	b, _ := testNodeDNS(t, func(m *D.Msg) {
		m.Answer = []D.RR{&D.A{Hdr: D.RR_Header{Name: "fixture.invalid.", Rrtype: D.TypeA, Class: D.ClassINET}, A: net.IPv4(192, 0, 2, 1)}}
	}, firstSent, nil)
	ns := []dns.NameServer{a, b}
	rs := dns.NewResolver(dns.Config{Main: ns, ProxyServer: ns})
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	if _, err := rs.Resolver.LookupIPv4(ctx, "fixture.invalid"); !errors.Is(err, resolver.ErrIPNotFound) {
		t.Fatal("proxy-only preference changed ordinary lookups", err)
	}
}
