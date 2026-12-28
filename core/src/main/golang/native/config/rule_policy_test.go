package config

import (
	"slices"
	"testing"

	"github.com/metacubex/mihomo/config"
)

func TestNodeDNSOverrideAppliesIndependentlyOfWebsiteDNS(t *testing.T) {
	const preset = `{"dns":{"proxy-server-nameserver":["https://doh.pub/dns-query","tls://223.5.5.5:853"]}}`
	for _, override := range []string{`{}`, preset} {
		raw := config.DefaultRawConfig()
		raw.DNS.Enable = true
		raw.DNS.RespectRules = true
		raw.DNS.NameServer = []string{"192.0.2.1"}
		raw.DNS.ProxyServerNameserver = []string{"192.0.2.2"}
		raw.DNS.Fallback = []string{"192.0.2.3"}
		raw.DNS.FallbackFilter.GeoIP = false // keep this parser test offline
		if err := applyOverride(raw, override); err != nil {
			t.Fatal(err)
		}
		if err := patchDns(raw, ""); err != nil {
			t.Fatal(err)
		}
		parsed, err := config.ParseRawConfig(raw)
		if err != nil {
			t.Fatal(err)
		}
		discardUnappliedConfig(parsed)
		dns := parsed.DNS
		if len(dns.NameServer) != 1 || dns.NameServer[0].Addr != "192.0.2.1:53" ||
			len(dns.Fallback) != 1 || dns.Fallback[0].Addr != "192.0.2.3:53" {
			t.Fatal("node override changed website DNS")
		}
		nodes := dns.ProxyServerNameserver
		if override == preset {
			if len(nodes) != 2 || nodes[0].Net != "https" || nodes[1].Net != "tls" ||
				nodes[0].ProxyName != "" || nodes[1].ProxyName != "" {
				t.Fatal("node DNS must use encrypted resolvers without a proxy dependency")
			}
		} else if len(nodes) != 1 || nodes[0].Addr != "192.0.2.2:53" {
			t.Fatal("default changed profile DNS")
		}
	}
}

func TestNodeDNSOverrideWithBuiltinDNS(t *testing.T) {
	for _, override := range []string{`{}`, `{"dns":{"proxy-server-nameserver":["tls://192.0.2.1:853"]}}`} {
		raw := config.DefaultRawConfig()
		raw.DNS.ProxyServerNameserver = []string{"192.0.2.2"}
		if err := applyOverride(raw, override); err != nil {
			t.Fatal(err)
		}
		if err := patchDns(raw, ""); err != nil {
			t.Fatal(err)
		}
		var want []string
		if override != "{}" {
			want = []string{"tls://192.0.2.1:853"}
		}
		if !slices.Equal(raw.DNS.ProxyServerNameserver, want) ||
			!slices.Equal(raw.DNS.NameServer, append(slices.Clone(defaultNameServers), "system://")) {
			t.Fatal("expected built-in DNS and only explicitly overridden node resolvers")
		}
	}
}

func TestAndroidSystemDNSAppendPreservesAuthoredPolicy(t *testing.T) {
	tests := []struct {
		name         string
		appendSystem bool
		input, want  []string
	}{
		{"opt_out", false, []string{"1.1.1.1"}, []string{"1.1.1.1"}},
		{"new_system", true, []string{"1.1.1.1"}, []string{"1.1.1.1", "system://"}},
		{"existing_system_stays_first", true, []string{"system://", "1.1.1.1"}, []string{"system://", "1.1.1.1"}},
		{"authored_duplicates_untouched", true, []string{"system://", "1.1.1.1", "system://"}, []string{"system://", "1.1.1.1", "system://"}},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			raw := config.DefaultRawConfig()
			raw.DNS.Enable = true
			raw.DNS.NameServer = slices.Clone(tt.input)
			raw.DNS.IPv6 = true
			raw.ClashForAndroid.AppendSystemDNS = tt.appendSystem
			ordered := []string{"IP-CIDR,192.168.0.0/16,DIRECT,no-resolve", "DOMAIN,example.org,REJECT", "MATCH,DIRECT"}
			raw.Rule = slices.Clone(ordered)
			for i := 0; i < 2; i++ {
				if err := patchDns(raw, ""); err != nil {
					t.Fatal(err)
				}
				if !slices.Equal(raw.DNS.NameServer, tt.want) || !raw.DNS.IPv6 || !slices.Equal(raw.Rule, ordered) {
					t.Fatalf("routing or DNS policy changed: %v", raw.DNS.NameServer)
				}
			}
		})
	}
}
