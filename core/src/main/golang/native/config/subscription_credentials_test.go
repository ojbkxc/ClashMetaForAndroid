package config

import (
	"bytes"
	"encoding/base64"
	"errors"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"

	MC "github.com/metacubex/mihomo/config"
)

func TestShareImportCredentialFailuresHavePrivateRowCodes(t *testing.T) {
	const valid = "anytls://synthetic@fixture.invalid:443#one"
	cases := []struct{ line, want string }{
		{"vless://11111111-1111-4111-8111-111111111111@fixture.invalid:443?security=reality#secret-name", "vless:missing-reality-key"},
		{"vless://11111111-1111-4111-8111-111111111111@fixture.invalid:443?security=reality&pbk=secret-key", "vless:invalid-reality"},
		{"vless://fixture.invalid:443?security=tls", "vless:missing-auth"},
		{"vless://11111111-1111-4111-8111-111111111111@fixture.invalid:443?security=tls&security=reality", "vless:invalid-parameters"},
		{"vless://11111111-1111-4111-8111-111111111111@fixture.invalid:443?Security=reality", "vless:invalid-parameters"},
		{"hy2://fixture.invalid:443#secret-name", "hysteria2:missing-auth"},
		{"anytls://@fixture.invalid:443", "anytls:missing-auth"},
		{"anytls://foo:@fixture.invalid:443", "anytls:missing-auth"},
		{"trojan://fixture@fixture.invalid:443?type=ws&user-agent=custom", "trojan:invalid-parameters"},
		{"vmess://11111111-1111-4111-8111-111111111111@fixture.invalid:443?type=ws&headers=custom", "vmess:invalid-parameters"},
		{"vmess://" + base64.StdEncoding.EncodeToString([]byte(`{"ps":"fixture","add":"fixture.invalid","port":"443","id":"11111111-1111-4111-8111-111111111111","net":"ws","headers":{"User-Agent":"custom"}}`)), "vmess:invalid-parameters"},
		{"unknown://secret-fixture", "unknown:unsupported-format"},
	}
	for _, tc := range cases {
		for _, encode := range []bool{false, true} {
			data := []byte("# comment\n" + valid + "\n" + tc.line)
			if encode {
				data = []byte(base64.StdEncoding.EncodeToString(data))
			}
			dir := t.TempDir()
			file := filepath.Join(dir, "config.yaml")
			if err := os.WriteFile(file, data, 0600); err != nil {
				t.Fatal(err)
			}
			err := FetchAndValid(dir, "", false, func(string) {})
			if err == nil || !errors.Is(err, errDownloadInvalid) || err.Error() != "subscription:node:2:"+tc.want {
				t.Fatalf("wrong safe row failure: %v", err)
			}
			retained, err := os.ReadFile(file)
			if err != nil || !bytes.Equal(retained, data) {
				t.Fatal("failed conversion rewrote staged file")
			}
		}
	}
}

func TestShareImportPreservesEncodedAuthenticationValues(t *testing.T) {
	const password = " 密@:#+?/%:fixture "
	fixtures := []string{
		"hy2://" + url.User(password).String() + "@fixture.invalid:443?sni=fixture.invalid",
		"anytls://" + url.User(password).String() + "@fixture.invalid:443?sni=fixture.invalid",
		"vless://11111111-1111-4111-8111-111111111111@fixture.invalid:443?security=TLS&security=TLS",
	}
	data, changed, err := normalizeSubscriptionBytes([]byte(strings.Join(fixtures, "\n")))
	if err != nil || !changed {
		t.Fatal("valid credentials rejected:", err)
	}
	cfg, err := MC.UnmarshalRawConfig(data)
	if err != nil || len(cfg.Proxy) != 3 {
		t.Fatal("invalid normalized profile")
	}
	for i := 0; i < 2; i++ {
		if cfg.Proxy[i]["password"] != password {
			t.Fatal("credential transformed")
		}
	}
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "config.yaml"), data, 0600); err != nil {
		t.Fatal(err)
	}
	if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
		t.Fatal("valid fixture rejected:", err)
	}
}

func TestSingBoxAuthAndRepresentableOptions(t *testing.T) {
	valid := `{"outbounds":[{"type":"hysteria2","server":"fixture.invalid","server_port":443,"password":"fixture:@+/?#密","up_mbps":12,"down_mbps":23,"tls":{"enabled":true}},{"type":"anytls","server":"fixture.invalid","server_port":443,"password":"fixture:@+/?#密","tls":{"enabled":true},"idle_session_timeout":"2m","idle_session_check_interval":"30s","min_idle_session":1}]}`
	data, changed, err := normalizeSubscriptionBytes([]byte(valid))
	if err != nil || !changed {
		t.Fatal(err)
	}
	cfg, err := MC.UnmarshalRawConfig(data)
	if err != nil || len(cfg.Proxy) != 2 {
		t.Fatal("wrong converted rows")
	}
	if cfg.Proxy[0]["password"] != "fixture:@+/?#密" || cfg.Proxy[1]["password"] != "fixture:@+/?#密" ||
		cfg.Proxy[0]["up"] != "12 Mbps" || cfg.Proxy[0]["down"] != "23 Mbps" ||
		cfg.Proxy[1]["idle-session-timeout"] != 120 || cfg.Proxy[1]["idle-session-check-interval"] != 30 || cfg.Proxy[1]["min-idle-session"] != 1 {
		t.Fatal("auth or options lost")
	}
	for _, tc := range []struct{ input, suffix string }{
		{strings.Replace(valid, `"password":"fixture:@+/?#密",`, "", 1), "1:hysteria2:missing-auth"},
		{strings.Replace(valid, `"2m"`, `"1.5s"`, 1), "2:anytls:invalid-parameters"},
		{`{"type":"vless","server":"fixture.invalid","server_port":443,"uuid":"11111111-1111-4111-8111-111111111111","tls":{"enabled":true,"reality":{"enabled":true}}}`, "1:vless:missing-reality-key"},
	} {
		_, changed, err := normalizeSubscriptionBytes([]byte(tc.input))
		if changed || err == nil || err.Error() != "subscription:node:"+tc.suffix {
			t.Fatalf("wrong row issue: %v", err)
		}
	}
}

func TestNativeMissingCredentialsRejectedAtPrimaryImportOnly(t *testing.T) {
	for _, tc := range []struct{ row, code string }{
		{"type: anytls, server: fixture.invalid, port: 443", "anytls:missing-auth"},
		{"type: vless, server: fixture.invalid, port: 443, tls: true", "vless:missing-auth"},
		{"type: vless, server: fixture.invalid, port: 443, uuid: fixture, tls: true, REALITY_OPTS: {short_id: '01'}", "vless:missing-reality-key"},
		{"type: vless, server: fixture.invalid, port: 443, uuid: fixture, tls: true, reality-opts: {public-key: fixture}", "vless:invalid-reality"},
	} {
		dir := t.TempDir()
		file := filepath.Join(dir, "config.yaml")
		data := []byte("proxies:\n  - {name: fixture, " + tc.row + "}\n")
		if err := os.WriteFile(file, data, 0600); err != nil {
			t.Fatal(err)
		}
		err := FetchAndValid(dir, "", false, func(string) {})
		if err == nil || err.Error() != "subscription:node:1:"+tc.code {
			t.Fatalf("wrong failure: %v", err)
		}
		after, err := os.ReadFile(file)
		if err != nil || !bytes.Equal(after, data) {
			t.Fatal("native config was rewritten")
		}
	}
	// Explicit disabled Reality settings and optional native HY2
	// authentication are supported by the core; the new guard must not
	// reinterpret their established semantics as a share-link error.
	cfg := &MC.RawConfig{Proxy: []map[string]any{
		{"type": "vless", "uuid": "fixture", "reality-opts": map[string]any{"public-key": "", "short-id": ""}},
		{"type": "hysteria2", "password": ""},
		{"type": "anytls", "PASSWORD": "fixture"},
	}}
	if err := validatePrimaryImportAuthentication(cfg); err != nil {
		t.Fatal(err)
	}
}

func TestNativeOptionalHysteria2PasswordPreservesAuthoredBytes(t *testing.T) {
	for _, password := range []string{"", ", password: ''", ", password: 'synthetic :+#密'"} {
		data := []byte("mode: rule\nproxies:\n  - {name: fixture, type: hysteria2, server: fixture.invalid, port: 443" + password + "}\n")
		dir := t.TempDir()
		file := filepath.Join(dir, "config.yaml")
		if err := os.WriteFile(file, data, 0600); err != nil {
			t.Fatal(err)
		}
		if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
			t.Fatal("native optional password invalidated:", err)
		}
		after, err := os.ReadFile(file)
		if err != nil || !bytes.Equal(data, after) {
			t.Fatal("native HY2 source was rewritten")
		}
	}
}
