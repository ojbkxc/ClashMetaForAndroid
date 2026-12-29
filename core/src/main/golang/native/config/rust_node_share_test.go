package config

import (
	"crypto/sha256"
	"encoding/hex"
	"net/url"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/common/convert"
	C "github.com/metacubex/mihomo/constant"
)

const rustShareHy2 = `{name: "本地线路1", type: hysteria2, server: "2001:db8::1", port: 443, password: "fixture:@/密", sni: example.test, skip-cert-verify: false, up: "10 Mbps", down: "20 Mbps", alpn: ["h3"]}`
const rustShareAnyTLS = `{name: "本地线路1", type: anytls, server: example.test, port: 8443, password: "fixture:@/#?密", sni: example.test, skip-cert-verify: false, udp: true}`

func rustShareFixture(node, members string) string {
	return "mode: rule\nproxies:\n  - " + node + "\nproxy-groups:\n  - {name: '线路组', type: select, proxies: [" + members + "]}\nrules: ['MATCH,线路组']\n"
}

func rustShareHash(data string) string {
	digest := sha256.Sum256([]byte(data))
	return hex.EncodeToString(digest[:])
}

func rustShareWrite(t *testing.T, dir, data string) string {
	t.Helper()
	if err := os.WriteFile(filepath.Join(dir, "config.yaml"), []byte(data), 0600); err != nil {
		t.Fatal("fixture write failed")
	}
	return rustShareHash(data)
}

func rustShareImportOnlyFixture(t *testing.T) {
	t.Helper()
	previous := rustImportOnly.Load()
	rustImportOnly.Store(true)
	t.Cleanup(func() { rustImportOnly.Store(previous) })
}

func TestRustLocalNodeShareSyntheticRoundTrip(t *testing.T) {
	rustShareImportOnlyFixture(t)
	for _, fixture := range []struct{ kind, node string }{{"hysteria2", rustShareHy2}, {"anytls", rustShareAnyTLS}} {
		t.Run(fixture.kind, func(t *testing.T) {
			dir := t.TempDir()
			data := rustShareFixture(fixture.node, "'本地线路1'")
			profileDigest := rustShareWrite(t, dir, data)
			if reason := rustProfileFields([]byte(data)); reason != "" {
				t.Fatalf("strict preview rejected fixture: %s", reason)
			}
			receipt := QueryRustNodeShare(dir, "线路组", "本地线路1", profileDigest)
			if len(receipt) != 64 {
				t.Fatal("missing static row digest")
			}
			row, digest := rustNodeShareRow(dir, "线路组", "本地线路1", profileDigest)
			if digest != receipt || row == nil {
				t.Fatal("row receipt changed")
			}
			link := ExportRustNodeShare(dir, "线路组", "本地线路1", profileDigest, receipt)
			u, err := url.Parse(link)
			if err != nil || u.Fragment != "Shared node" || len(link) > 1800 || strings.Contains(link, "本地线路1") {
				t.Fatal("invalid URI or source metadata exposed")
			}

			// Only synthetic secrets enter the pinned parser in tests. Production
			// query/export must never call converter logging paths on credentials.
			got, err := convert.ConvertsV2Ray([]byte(link))
			if err != nil || len(got) != 1 {
				t.Fatal("pinned URI parser failed")
			}
			parsed := got[0]
			dialer := &blockedValidationDialer{}
			proxy, err := adapter.ParseProxy(parsed, adapter.WithDialerForAPI(dialer))
			if err != nil || proxy == nil {
				t.Fatal("pinned adapter rejected shared fixture")
			}
			defer proxy.Close()
			wantType := C.Hysteria2
			if fixture.kind == "anytls" {
				wantType = C.AnyTLS
			}
			if proxy.Type() != wantType || proxy.Addr() != u.Host || !proxy.SupportUDP() || dialer.attempts != 0 {
				t.Fatal("adapter endpoint/type/UDP changed or unexpected dial")
			}
			for k, want := range row {
				switch k {
				case "name":
					continue
				case "port":
					if parsed[k] != u.Port() {
						t.Fatal("port changed")
					}
				case "alpn":
					if !reflect.DeepEqual(parsed[k], []string{"h3"}) {
						t.Fatal("ALPN changed")
					}
				default:
					if !reflect.DeepEqual(parsed[k], want) {
						t.Fatalf("field %s changed", k)
					}
				}
			}
		})
	}
}

func TestRustLocalNodeShareRequiresCurrentProfileAndGroupReceipt(t *testing.T) {
	rustShareImportOnlyFixture(t)
	dir := t.TempDir()
	data := rustShareFixture(rustShareHy2, "'本地线路1'")
	profileDigest := rustShareWrite(t, dir, data)
	receipt := QueryRustNodeShare(dir, "线路组", "本地线路1", profileDigest)
	if receipt == "" {
		t.Fatal("valid source unavailable")
	}
	for _, invalidGroup := range []string{"GLOBAL", "other", "本地线路1", ""} {
		if QueryRustNodeShare(dir, invalidGroup, "本地线路1", profileDigest) != "" ||
			ExportRustNodeShare(dir, invalidGroup, "本地线路1", profileDigest, receipt) != "" {
			t.Fatal("unverified group acquired share")
		}
	}
	if QueryRustNodeShare(dir, "线路组", "missing", profileDigest) != "" ||
		ExportRustNodeShare(dir, "线路组", "本地线路1", profileDigest, strings.Repeat("a", 64)) != "" ||
		QueryRustNodeShare(dir, "线路组", "本地线路1", "") != "" {
		t.Fatal("unverified node or receipt acquired share")
	}
	// Even unchanged row bytes cannot be exported against a different source
	// generation (including edited rules/line endings or outer metadata).
	newProfile := rustShareWrite(t, dir, data+"# fixture changed\n")
	if newProfile == profileDigest || ExportRustNodeShare(dir, "线路组", "本地线路1", profileDigest, receipt) != "" {
		t.Fatal("stale profile reused")
	}
	if newReceipt := QueryRustNodeShare(dir, "线路组", "本地线路1", newProfile); newReceipt != receipt {
		t.Fatal("identical static row should have identical digest")
	}
	newProfile = rustShareWrite(t, dir, strings.Replace(data, "fixture:@/密", "another-fixture", 1))
	if ExportRustNodeShare(dir, "线路组", "本地线路1", newProfile, receipt) != "" {
		t.Fatal("stale row reused")
	}
}

func TestRustLocalNodeShareRejectsUnsupportedOrAmbiguousRows(t *testing.T) {
	rustShareImportOnlyFixture(t)
	reality := `{name: "本地线路1", type: vless, server: example.test, port: 443, uuid: "00000000-0000-4000-8000-000000000001", network: tcp, udp: true, tls: true, client-fingerprint: chrome, servername: example.test, flow: xtls-rprx-vision, reality-opts: {public-key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", short-id: "12"}}`
	cases := map[string]string{
		"duplicate member":                rustShareFixture(rustShareHy2, "'本地线路1', '本地线路1'"),
		"duplicate row":                   strings.Replace(rustShareFixture(rustShareHy2, "'本地线路1'"), "proxy-groups:", "  - "+rustShareAnyTLS+"\nproxy-groups:", 1),
		"provider":                        rustShareFixture(rustShareHy2, "'本地线路1'") + "proxy-providers: {}\n",
		"insecure":                        rustShareFixture(strings.Replace(rustShareHy2, "skip-cert-verify: false", "skip-cert-verify: true", 1), "'本地线路1'"),
		"unsupported lowercase bandwidth": rustShareFixture(strings.Replace(rustShareHy2, "10 Mbps", "10 mbps", 1), "'本地线路1'"),
		"unsupported numeric bandwidth":   rustShareFixture(strings.Replace(rustShareHy2, `"10 Mbps"`, "10", 1), "'本地线路1'"),
		"unsupported ALPN":                rustShareFixture(strings.Replace(rustShareHy2, `["h3"]`, `["h3","h3"]`, 1), "'本地线路1'"),
		"unsupported udp false":           rustShareFixture(strings.Replace(rustShareAnyTLS, "udp: true", "udp: false", 1), "'本地线路1'"),
		"unsupported udp missing":         rustShareFixture(strings.Replace(rustShareAnyTLS, ", udp: true", "", 1), "'本地线路1'"),
		"unsupported pool setting":        rustShareFixture(strings.Replace(rustShareAnyTLS, "udp: true", "udp: true, min-idle-session: 1", 1), "'本地线路1'"),
		"unsupported VLESS without xudp":  rustShareFixture(reality, "'本地线路1'"),
		"xudp not accepted by preview":    rustShareFixture(strings.Replace(reality, "udp: true", "udp: true, xudp: true", 1), "'本地线路1'"),
	}
	for title, data := range cases {
		t.Run(title, func(t *testing.T) {
			dir := t.TempDir()
			digest := rustShareWrite(t, dir, data)
			if QueryRustNodeShare(dir, "线路组", "本地线路1", digest) != "" {
				t.Fatal("lossy or ambiguous row was offered")
			}
		})
	}
}

func TestRustLocalNodeShareNoGoRuntimeAndBounds(t *testing.T) {
	rustShareImportOnlyFixture(t)
	dir := t.TempDir()
	data := rustShareFixture(rustShareHy2, "'本地线路1'")
	profile := rustShareWrite(t, dir, data)
	receipt := QueryRustNodeShare(dir, "线路组", "本地线路1", profile)
	if receipt == "" {
		t.Fatal("valid row unavailable")
	}
	rustImportOnly.Store(false)
	if QueryRustNodeShare(dir, "线路组", "本地线路1", profile) != "" ||
		ExportRustNodeShare(dir, "线路组", "本地线路1", profile, receipt) != "" {
		t.Fatal("Rust-only native share was enabled in Go core")
	}
	rustImportOnly.Store(true)
	oversized := rustShareFixture(strings.Replace(rustShareHy2, "fixture:@/密", strings.Repeat("%", 1000), 1), "'本地线路1'")
	profile = rustShareWrite(t, dir, oversized)
	if QueryRustNodeShare(dir, "线路组", "本地线路1", profile) != "" {
		t.Fatal("oversized URI was offered")
	}
	profile = rustShareWrite(t, dir, strings.Repeat("x", rustProfileMax+1))
	if QueryRustNodeShare(dir, "线路组", "本地线路1", profile) != "" {
		t.Fatal("oversized file was offered")
	}
	target := t.TempDir()
	profile = rustShareWrite(t, target, data)
	src := filepath.Join(dir, "config.yaml")
	if os.Remove(src) != nil || os.Symlink(filepath.Join(target, "config.yaml"), src) != nil {
		t.Fatal("symlink test fixture failed")
	}
	if QueryRustNodeShare(dir, "线路组", "本地线路1", profile) != "" {
		t.Fatal("symlink was offered")
	}
}
