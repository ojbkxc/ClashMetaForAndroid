package config

import (
	"slices"
	"testing"

	"github.com/metacubex/mihomo/config"
)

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
