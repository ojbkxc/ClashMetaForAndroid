package config

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Real pinned parser -> private staged local File import. No actual endpoint or
// credential, no provider, no network: all synthetic leaf addresses invalid.
func TestLocalSharedNodeImportThroughActualFetchAndRustGate(t *testing.T) {
	previous := rustImportOnly.Load()
	defer rustImportOnly.Store(previous)
	hy2 := map[string]any{"name": "fixture", "type": "hysteria2", "server": "2001:db8::1", "port": 443,
		"password": "fixture:@/密", "sni": "example.invalid", "skip-cert-verify": false,
		"up": "10 Mbps", "down": "20 Mbps", "alpn": []any{"h3"}}
	anytls := map[string]any{"name": "fixture", "type": "anytls", "server": "example.invalid", "port": 8443,
		"password": "fixture:@/#?密", "sni": "example.invalid", "skip-cert-verify": false, "udp": true}
	vless := map[string]any{"name": "fixture", "type": "vless", "server": "example.invalid", "port": 443,
		"uuid": "00000000-0000-4000-8000-000000000001", "network": "tcp", "udp": true, "xudp": true,
		"tls": true, "client-fingerprint": "chrome", "servername": "example.invalid", "flow": "xtls-rprx-vision",
		"encryption": "none", "reality-opts": map[string]any{"public-key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "short-id": "12"}}
	for _, row := range []map[string]any{hy2, anytls, vless} {
		kind := row["type"].(string)
		t.Run(kind, func(t *testing.T) {
			link, ok := encodeNodeURI(row)
			if !ok {
				t.Fatal("fixture share unsupported")
			}
			// The same three synthetic share bytes are rendered and decoded
			// by app/SubscriptionQrReaderTest. Pin the hash here so the
			// genuine native output cannot silently drift from the QR test.
			want := map[string]string{
				"hysteria2": "0510b6434ea889b21b0c97eb530914934c176ee4002fecc61212ba5197758c2f",
				"anytls":    "887896f92a58e6155dfec0113e182fe77841e64206f06a1f4fe08d75e140a852",
				"vless":     "0ca3c2f2b03c96982a03d2f13002f3e4386384d58fc8c5ab709aec8c74b44eeb",
			}
			if rustShareHash(link) != want[kind] {
				t.Fatal("native share differs from synthetic QR test")
			}
			original := t.TempDir()
			const unchanged = "original-subscription-synthetic"
			if err := os.WriteFile(filepath.Join(original, "config.yaml"), []byte(unchanged), 0600); err != nil {
				t.Fatal(err)
			}
			for _, rust := range []bool{false, true} {
				rustImportOnly.Store(rust)
				dir := t.TempDir()
				path := filepath.Join(dir, "config.yaml")
				if err := os.WriteFile(path, []byte(link+"\n"), 0600); err != nil {
					t.Fatal(err)
				}
				err := FetchAndValid(dir, "", false, func(string) {})
				if rust && kind == "vless" {
					data, readErr := os.ReadFile(path)
					if err == nil || readErr != nil || string(data) != link+"\n" {
						t.Fatal("Rust VLESS xudp restriction silently relaxed")
					}
					previousData, err := os.ReadFile(filepath.Join(original, "config.yaml"))
					if err != nil || string(previousData) != unchanged {
						t.Fatal("existing subscription was changed")
					}
					continue
				}
				if err != nil {
					t.Fatal("actual staged local import failed")
				}
				data, err := os.ReadFile(path)
				if err != nil || !nativeProfile(data) {
					t.Fatal("invalid generated profile")
				}
				if rust && kind != "vless" {
					if reason := rustProfileFields(data); reason != "" {
						t.Fatalf("strict Rust gate rejected exact share: %s", reason)
					}
					digest := rustShareHash(string(data))
					receipt := QueryRustNodeShare(dir, "PROXY", "Shared node", digest)
					if receipt == "" || ExportRustNodeShare(dir, "PROXY", "Shared node", digest, receipt) != link {
						t.Fatal("canonical imported profile changed independent share")
					}
				}
				previousData, err := os.ReadFile(filepath.Join(original, "config.yaml"))
				if err != nil || string(previousData) != unchanged {
					t.Fatal("existing subscription was changed")
				}
			}
		})
	}
}

func TestRustLocalSharedNormalizationNeverDropsMeaningfulOptionsOrRewritesNativeProfiles(t *testing.T) {
	row := map[string]any{"name": "fixture", "type": "anytls", "server": "example.invalid", "port": 443,
		"password": "fixture:@/#?密", "sni": "example.invalid", "udp": true}
	link, ok := encodeNodeURI(row)
	if !ok {
		t.Fatal("fixture unavailable")
	}
	converted, changed, err := normalizeSubscriptionBytes([]byte(link))
	if err != nil || !changed {
		t.Fatal("pinned conversion failed")
	}
	if rustProfileFields(converted) == "" {
		t.Fatal("fixture no longer demonstrates the strict converter mismatch")
	}
	if data, ok := normalizeRustLocalSharedProfile([]byte(link), converted); !ok || rustProfileFields(data) != "" {
		t.Fatal("exact local share normalization not admitted")
	}
	for name, invalid := range map[string]string{
		"unknown parameter":              strings.Replace(link, "#", "&extra=fixture#", 1),
		"explicit username and password": strings.Replace(link, "anytls://", "anytls://username:", 1),
		"pin":                            strings.Replace(link, "#", "&hpkp=fixture#", 1),
		"empty value":                    strings.Replace(link, "#", "&hpkp=#", 1),
		"unsafe TLS":                     strings.Replace(link, "#", "&insecure=1#", 1),
		"noncanonical label":             strings.Replace(link, "Shared%20node", "other", 1),
		"outside list":                   "# comment\n" + link,
		"double entry":                   link + "\n" + link,
	} {
		// The actual importer can reject an invalid URI earlier. If it
		// converts it, equivalence must still reject the normalization.
		data, changed, err := normalizeSubscriptionBytes([]byte(invalid))
		if err == nil && changed {
			if _, ok := normalizeRustLocalSharedProfile([]byte(invalid), data); ok {
				t.Fatalf("admitted %s", name)
			}
		}
	}
	var document map[string]any
	if json.Unmarshal(converted, &document) != nil {
		t.Fatal("fixture conversion invalid")
	}
	leaf := document["proxies"].([]any)[0].(map[string]any)
	for _, field := range []string{"username", "password"} {
		saved := leaf[field]
		leaf[field] = "different-fixture"
		bad, _ := json.Marshal(document)
		if _, ok := normalizeRustLocalSharedProfile([]byte(link), bad); ok {
			t.Fatalf("reinterpreted %s", field)
		}
		leaf[field] = saved
	}
	previous := rustImportOnly.Load()
	defer rustImportOnly.Store(previous)
	rustImportOnly.Store(true)
	dir := t.TempDir()
	path := filepath.Join(dir, "config.yaml")
	malformed := strings.Replace(link, "#", "&extra=fixture#", 1)
	if err := os.WriteFile(path, []byte(malformed), 0600); err != nil {
		t.Fatal(err)
	}
	if err := FetchAndValid(dir, "", false, func(string) {}); err == nil {
		t.Fatal("non-equivalent marked share accepted")
	}
	unchanged, _ := os.ReadFile(path)
	if string(unchanged) != malformed {
		t.Fatal("invalid marked share rewrote its draft")
	}
	// A cloned/remote source retains its provenance and must not acquire
	// the local-only compatibility normalization.
	if err := os.WriteFile(path, []byte(link), 0600); err != nil {
		t.Fatal(err)
	}
	if err := FetchAndValid(dir, "https://example.invalid", false, func(string) {}); err != nil {
		t.Fatal("existing validation unexpectedly failed")
	}
	cloned, _ := os.ReadFile(path)
	if rustProfileFields(cloned) == "" {
		t.Fatal("local-only normalization applied to nonblank source")
	}
	native := []byte(rustShareFixture(rustShareAnyTLS, "'本地线路1'"))
	if err := os.WriteFile(path, native, 0600); err != nil {
		t.Fatal(err)
	}
	if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
		t.Fatal(err)
	}
	after, _ := os.ReadFile(path)
	if string(after) != string(native) {
		t.Fatal("user-authored native profile rewritten")
	}
}
