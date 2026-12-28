package config

import (
	"slices"
	"testing"

	"github.com/metacubex/mihomo/config"
)

func TestNodeDNSOverrideAppliesIndependentlyOfWebsiteDNS(t *testing.T) {
	const preset = `{"dns":{"proxy-server-nameserver":["https://doh.pub/dns-query","tls://223.5.5.5:853"]}}`
	const follow = `{"dns":{"proxy-server-nameserver":null}}`
	const custom = `{"dns":{"proxy-server-nameserver":["tls://192.0.2.4:853"]}}`
	const mode = `{"mode":"rule"}`
	for _, tc := range []struct {
		persist, session, want string
	}{
		{defaultPersistOverride, defaultSessionOverride, "192.0.2.2:53"},
		{`{"dns":{"ipv6":false}}`, mode, "192.0.2.2:53"},
		{preset, mode, "encrypted"},
		{follow, mode, "192.0.2.2:53"},
		{custom, mode, "192.0.2.4:853"},
		{follow, custom, "192.0.2.4:853"},
		{custom, follow, "192.0.2.2:53"},
	} {
		raw := config.DefaultRawConfig()
		raw.DNS.Enable = true
		raw.DNS.RespectRules = true
		raw.DNS.NameServer = []string{"192.0.2.1"}
		raw.DNS.ProxyServerNameserver = []string{"192.0.2.2"}
		raw.DNS.Fallback = []string{"192.0.2.3"}
		raw.DNS.FallbackFilter.GeoIP = false // keep this parser test offline
		applyOverrides(raw, tc.persist, tc.session)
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
		if tc.want == "encrypted" {
			if len(nodes) != 2 || nodes[0].Net != "https" || nodes[1].Net != "tls" ||
				nodes[0].Addr != "https://doh.pub:443/dns-query" || nodes[1].Addr != "223.5.5.5:853" ||
				nodes[0].ProxyName != "" || nodes[1].ProxyName != "" {
				t.Fatal("node DNS must use encrypted resolvers without a proxy dependency")
			}
		} else if len(nodes) != 1 || nodes[0].Addr != tc.want {
			t.Fatalf("node DNS did not honor the selected resolver %s", tc.want)
		}
	}
}

func TestNodeDNSOverrideWithBuiltinDNS(t *testing.T) {
	for _, tc := range []struct {
		override string
		want     []string
	}{
		{`{}`, []string{"https://doh.pub/dns-query", "tls://223.5.5.5:853"}},
		{`{"dns":{"proxy-server-nameserver":null}}`, nil},
		{`{"dns":{"proxy-server-nameserver":["tls://192.0.2.1:853"]}}`, []string{"tls://192.0.2.1:853"}},
	} {
		raw := config.DefaultRawConfig()
		raw.DNS.ProxyServerNameserver = []string{"192.0.2.2"}
		applyOverrides(raw, tc.override, defaultSessionOverride)
		if err := patchDns(raw, ""); err != nil {
			t.Fatal(err)
		}
		if !slices.Equal(raw.DNS.ProxyServerNameserver, tc.want) ||
			!slices.Equal(raw.DNS.NameServer, append(slices.Clone(defaultNameServers), "system://")) {
			t.Fatal("expected built-in website DNS and the selected node policy")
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

func TestAutoNodeDNSPreservesProfileListAndBootstrap(t *testing.T) {
	for _, tc := range []struct {
		name    string
		profile []string
		persist string
		session string
		want    []string
	}{
		{"absent", nil, `{}`, `{}`, []string{"https://doh.pub/dns-query", "tls://223.5.5.5:853"}},
		{"empty", []string{}, `{}`, `{}`, []string{}},
		{"authored", []string{"tls://192.0.2.1:853"}, `{}`, `{"mode":"rule"}`, []string{"tls://192.0.2.1:853"}},
		{"explicit_empty", []string{"tls://192.0.2.1:853"}, `{"dns":{"proxy-server-nameserver":[]}}`, `{}`, []string{}},
		{"follow_absent", nil, `{"dns":{"proxy-server-nameserver":null}}`, `{}`, nil},
		{"invalid_keeps_profile", []string{"tls://192.0.2.1:853"}, `{"dns":{"proxy-server-nameserver":false}}`, `{}`, []string{"tls://192.0.2.1:853"}},
		{"invalid_session_keeps_override", []string{"tls://192.0.2.1:853"}, `{"dns":{"proxy-server-nameserver":["tls://192.0.2.2:853"]}}`, `{"dns":{"proxy-server-nameserver":false}}`, []string{"tls://192.0.2.2:853"}},
		{"session_follow", []string{"tls://192.0.2.1:853"}, `{"dns":{"proxy-server-nameserver":["tls://192.0.2.2:853"]}}`, `{"dns":{"proxy-server-nameserver":null}}`, []string{"tls://192.0.2.1:853"}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			raw := config.DefaultRawConfig()
			raw.DNS.Enable = true
			raw.DNS.ProxyServerNameserver = slices.Clone(tc.profile)
			raw.DNS.DefaultNameserver = []string{"tls://192.0.2.9:853"}
			raw.DNS.NameServer = []string{"https://192.0.2.8/dns-query"}
			raw.DNS.IPv6 = true
			raw.Rule = []string{"MATCH,DIRECT"}
			applyOverrides(raw, tc.persist, tc.session)
			if err := patchDns(raw, ""); err != nil {
				t.Fatal(err)
			}
			if !slices.Equal(raw.DNS.ProxyServerNameserver, tc.want) ||
				(raw.DNS.ProxyServerNameserver == nil) != (tc.want == nil) {
				t.Fatal("node resolver policy changed or lost nil/empty distinction")
			}
			if !slices.Equal(raw.DNS.DefaultNameserver, []string{"tls://192.0.2.9:853"}) ||
				!slices.Equal(raw.DNS.NameServer, []string{"https://192.0.2.8/dns-query"}) ||
				!raw.DNS.IPv6 || !slices.Equal(raw.Rule, []string{"MATCH,DIRECT"}) {
				t.Fatal("bootstrap, website DNS, IPv6 or routing policy changed")
			}
		})
	}
}

func TestAutoNodeDNSFromSubscriptionYAML(t *testing.T) {
	for _, tc := range []struct {
		line string
		want []string
	}{
		{"", []string{"https://doh.pub/dns-query", "tls://223.5.5.5:853"}},
		{"  proxy-server-nameserver: []\n", []string{}},
		{"  proxy-server-nameserver: [tls://192.0.2.3:853]\n", []string{"tls://192.0.2.3:853"}},
	} {
		raw, err := config.UnmarshalRawConfig([]byte("dns:\n  enable: true\n" + tc.line))
		if err != nil {
			t.Fatal(err)
		}
		applyOverrides(raw, defaultPersistOverride, defaultSessionOverride)
		if !slices.Equal(raw.DNS.ProxyServerNameserver, tc.want) {
			t.Fatal("raw subscription resolver intent was not preserved")
		}
	}
}
