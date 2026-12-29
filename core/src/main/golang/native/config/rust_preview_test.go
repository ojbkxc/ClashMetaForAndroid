package config

import (
	"go.yaml.in/yaml/v3"

	"os"
	"path/filepath"
	"strings"
	"testing"
)

const previewProfile = `mode: rule
proxies:
  - {name: Test, type: anytls, server: example.invalid, port: 443, password: test-only, sni: example.invalid}
proxy-groups:
  - {name: Routes, type: select, proxies: [Test]}
rules:
  - DOMAIN-SUFFIX,example.invalid,Routes
  - MATCH,REJECT
`

func TestRustAcceptsBasicProfilesWithoutModifyingThem(t *testing.T) {
	for _, p := range []string{previewProfile,
		strings.Replace(previewProfile, "type: anytls", "type: hysteria2", 1),
		strings.Replace(previewProfile, "type: anytls, server: example.invalid, port: 443, password: test-only, sni: example.invalid", "type: vless, server: example.invalid, port: 443, uuid: ffffffff-ffff-4fff-8fff-ffffffffffff, tls: true, servername: example.invalid, reality-opts: {public-key: test-only}", 1),
		`{"proxies":[{"name":"local-test","type":"socks5","server":"127.0.0.1","port":1080}],"rules":["MATCH,local-test"]}`,
	} {
		dir := t.TempDir()
		path := filepath.Join(dir, "config.yaml")
		if err := os.WriteFile(path, []byte(p), 0600); err != nil {
			t.Fatal(err)
		}
		got := RustProfileCheck(dir)
		var result map[string]any
		if !strings.HasPrefix(got, "ok:") || yaml.Unmarshal([]byte(strings.TrimPrefix(got, "ok:")), &result) != nil || result["strict"] != true || result["connection-notes"] != false {
			t.Error("missing strict runtime policy")
		}
		for _, section := range []string{"traffic-ledger", "logbook"} {
			pref, ok := result[section].(map[string]any)
			if !ok || pref["enable"] != false {
				t.Error("missing privacy settings")
			}
		}
		b, err := os.ReadFile(path)
		if err != nil || string(b) != p {
			t.Fatal("input changed")
		}
	}
}
func TestRustRefusesIgnoredPolicyAndInvalidCredentials(t *testing.T) {
	base := previewProfile
	tests := []string{
		"dns: {nameserver: [system]}\n" + base,
		"rule-providers: {}\n" + base,
		"mixed-port: 7890\n" + base,
		"sniffer: {enable: true}\n" + base,
		"tun: {enable: true}\n" + base,
		"secret: secret-for-test\n" + base,
		strings.Replace(base, "password: test-only", "password: 1234", 1),
		strings.Replace(base, "- MATCH,REJECT", "- MATCH,Missing", 1),
		strings.Replace(base, "  - MATCH,REJECT", "", 1),
		strings.Replace(base, "proxies: [Test]", "proxies: [Missing]", 1),
		strings.Replace(base, "type: anytls", "type: unknown", 1),
		strings.Replace(base, "type: anytls", "dialer-proxy: Test, type: anytls", 1),
		strings.Replace(base, "type: anytls", "type: wrong, type: anytls", 1),
		"mode: rule\n" + base, base + "---\n{}\n",
		strings.Replace(base, "type: anytls, server: example.invalid, port: 443, password: test-only, sni: example.invalid", "type: vless, server: example.invalid, port: 443, uuid: testonly, tls: true, servername: example.invalid, reality-opts: {}", 1),
	}
	for i, p := range tests {
		if r := rustProfileFields([]byte(p)); r == "" || strings.Contains(r, "secret-for-test") {
			t.Errorf("unsafe test %d accepted or leaked", i)
		}
	}
}
