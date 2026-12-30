package config

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	MC "github.com/metacubex/mihomo/config"
	"go.yaml.in/yaml/v3"
)

// Real old converter/staging and static authentication checks, on synthetic
// data only. No download, provider loading, proxy dial or engine activation.
func TestLegacyRustUpgradePrimaryCorpus(t *testing.T) {
	const native = "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: fixture.example.invalid, port: 443, password: 'fixture', udp: true}\nproxy-groups:\n  - {name: PROXY, type: select, proxies: [Fixture]}\nrules: ['MATCH,PROXY']\n"
	const hy2 = "hysteria2://fixture%3A%40@hy.example.invalid:443?sni=hy.example.invalid&alpn=h3#HY2"
	const anytls = "anytls://fixture%3A%40@at.example.invalid:443?sni=at.example.invalid#AnyTLS"
	const sing = `{"outbounds":[{"type":"hysteria2","tag":"HY2","server":"hy.example.invalid","server_port":443,"password":"fixture:@","tls":{"enabled":true,"server_name":"hy.example.invalid","alpn":["h3"]}},{"type":"anytls","tag":"AnyTLS","server":"at.example.invalid","server_port":443,"password":"fixture:@","tls":{"enabled":true,"server_name":"at.example.invalid"}},{"type":"http","tag":"HTTP","server":"http.example.invalid","server_port":80},{"type":"socks","tag":"SOCKS","server":"socks.example.invalid","server_port":1080,"version":"5"}]}`
	const ss = `{"version":1,"servers":[{"remarks":"Fixture","server":"ss.example.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"}]}`
	const provider = "mode: rule\nproxy-providers:\n  fixture: {type: file, path: ./providers/fixture.yaml}\nproxy-groups:\n  - {name: PROXY, type: select, use: [fixture]}\nrules: ['MATCH,PROXY']\n"
	root := filepath.Join("..", "..", "..", "..", "..", "..", "platform", "rust-profile-import", "tests", "fixtures", "legacy_go")
	manifestBytes, err := os.ReadFile(filepath.Join(root, "manifest.json"))
	if err != nil {
		t.Fatal("old primary fixture manifest missing")
	}
	var manifest map[string]struct {
		Primary string `json:"primary_sha256"`
		Preview string `json:"old_preview"`
		Runtime string `json:"runtime_sha256"`
		Targets string `json:"target_sha256"`
	}
	if json.Unmarshal(manifestBytes, &manifest) != nil || len(manifest) != 8 {
		t.Fatal("invalid fixture manifest")
	}
	for _, tc := range []struct{ name, input string }{
		{"native-static", native},
		{"old-hy2-uri", hy2},
		{"old-anytls-uri", anytls},
		{"old-mixed-uri", hy2 + "\n" + anytls + "\n"},
		{"old-singbox-nodes", sing},
		{"old-sip008", ss},
		{"native-dns-option", native + "dns: {enable: false}\n"},
		{"native-provider", provider},
	} {
		t.Run(tc.name, func(t *testing.T) {
			dir := t.TempDir()
			path := filepath.Join(dir, "config.yaml")
			if err := os.WriteFile(path, []byte(tc.input), 0600); err != nil {
				t.Fatal("synthetic staging failed")
			}
			// Old Go (not Rust-local-share) staging. Its installed primary is
			// exactly this byte output; do not normalize/correct it for Rust.
			if err := normalizePrimarySubscription(path); err != nil {
				t.Fatal("old staging converter rejected fixture")
			}
			primary, err := os.ReadFile(path)
			if err != nil || !nativeProfile(primary) {
				t.Fatal("old primary not recognized")
			}
			raw, err := MC.UnmarshalRawConfig(primary)
			if err != nil || validatePrimaryImportAuthentication(raw) != nil {
				t.Fatal("old static parse/authentication rejected fixture")
			}
			if err := normalizePrimarySubscription(path); err != nil {
				t.Fatal("old native normalization not idempotent")
			}
			again, err := os.ReadFile(path)
			if err != nil || !bytes.Equal(primary, again) {
				t.Fatal("old native primary changed on second normalization")
			}
			preview := RustProfileCheck(dir)
			code := preview
			runtimeHash, targetHash := "-", "-"
			if strings.HasPrefix(preview, "ok:") {
				code = "ok"
				var runtime map[string]any
				if yaml.Unmarshal([]byte(strings.TrimPrefix(preview, "ok:")), &runtime) != nil {
					t.Fatal("old static runtime invalid")
				}
				canonical, err := json.Marshal(runtime)
				if err != nil {
					t.Fatal("old static runtime serialization failed")
				}
				targets, err := json.Marshal(rustTestFingerprints(t, string(primary)))
				if err != nil {
					t.Fatal("old static fingerprint serialization failed")
				}
				runtimeHash = hexDigest(canonical)
				targetHash = hexDigest(targets)
			}
			fixture := filepath.Join(root, tc.name+".config")
			checked, err := os.ReadFile(fixture)
			if err != nil || !bytes.Equal(primary, checked) {
				t.Fatal("old raw primary differs from exact frozen fixture")
			}
			golden, ok := manifest[tc.name]
			if !ok || golden.Primary != hexDigest(primary) || golden.Preview != code || golden.Runtime != runtimeHash || golden.Targets != targetHash {
				t.Fatal("historical static compatibility receipt changed")
			}

		})
	}
}

func hexDigest(input []byte) string {
	digest := sha256.Sum256(input)
	return hex.EncodeToString(digest[:])
}
