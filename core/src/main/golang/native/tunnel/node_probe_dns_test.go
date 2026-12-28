package tunnel

import (
	"context"
	"errors"
	"net"
	"net/netip"
	"testing"
	"time"

	"github.com/metacubex/mihomo/component/dialer"
	"github.com/metacubex/mihomo/component/resolver"
)

// Implements only the methods exercised by the real probe dialer. Any
// unexpected request through this fake resolver panics rather than performing
// network traffic.
type probeDNSFixture struct {
	resolver.Resolver
	err    error
	called int
}

func (r *probeDNSFixture) Invalid() bool { return true }
func (r *probeDNSFixture) LookupIPv4(context.Context, string) ([]netip.Addr, error) {
	r.called++
	return nil, r.err
}

func TestProbeDNSPreSocketFailuresKeepTypedEvidence(t *testing.T) {
	for _, tc := range []struct {
		name string
		err  error
		want error
		kind diagnosticReason
	}{
		{"empty_answer", nil, dialer.ErrorNoIpAddress, probeDNS},
		{"not_found", resolver.ErrIPNotFound, resolver.ErrIPNotFound, probeDNS},
		{"dns_timeout", &net.DNSError{IsTimeout: true}, nil, probeDNSTimeout},
		{"family_mismatch", resolver.ErrIPVersion, resolver.ErrIPVersion, probeUnsupported},
	} {
		t.Run(tc.name, func(t *testing.T) {
			fixture := &probeDNSFixture{err: tc.err}
			path := &probeSocketPath{
				current: func() bool { return true },
				bind: func(int) bool {
					t.Fatal("DNS failure opened a probe socket")
					return false
				},
			}
			ctx, cancel := context.WithTimeout(context.Background(), time.Second)
			defer cancel()
			conn, err := path.dialContext(ctx, "tcp4", "offline-probe-fixture.invalid:443", []dialer.Option{dialer.WithResolver(fixture)})
			if conn != nil {
				conn.Close()
				t.Fatal("unexpected probe connection")
			}
			if err == nil || (tc.want != nil && !errors.Is(err, tc.want)) ||
				classifyProbeError(err, "tcp") != tc.kind || fixture.called != 1 {
				t.Fatalf("incorrect pre-socket evidence: %v, lookups=%d", err, fixture.called)
			}
		})
	}
}

func TestProbeUsesInstalledNodeResolverUnlessAdapterSpecifiesOne(t *testing.T) {
	installed := &probeDNSFixture{err: resolver.ErrIPNotFound}
	explicit := &probeDNSFixture{err: resolver.ErrIPVersion}
	old := resolver.ProxyServerHostResolver
	resolver.ProxyServerHostResolver = installed
	defer func() { resolver.ProxyServerHostResolver = old }()

	path := &probeSocketPath{
		current: func() bool { return true },
		bind: func(int) bool {
			t.Fatal("negative resolver result opened a probe socket")
			return false
		},
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	address := "offline-probe-fixture.invalid:443"
	if _, err := path.dialContext(ctx, "tcp4", address, nil); !errors.Is(err, resolver.ErrIPNotFound) {
		t.Fatalf("installed node resolver not used: %v", err)
	}
	if _, err := path.dialContext(ctx, "tcp4", address, []dialer.Option{dialer.WithResolver(explicit)}); !errors.Is(err, resolver.ErrIPVersion) {
		t.Fatalf("explicit adapter resolver not used: %v", err)
	}
	if installed.called != 1 || explicit.called != 1 {
		t.Fatalf("unexpected resolver calls: installed=%d explicit=%d", installed.called, explicit.called)
	}
}
