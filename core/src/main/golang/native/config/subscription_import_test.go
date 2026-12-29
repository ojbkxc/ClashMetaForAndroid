package config

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"errors"
	"net/url"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	MC "github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
)

// Every host, password and label is synthetic. Import validation constructs
// the configured adapters but does not connect to them or start the tunnel.
func ssrFixture(name, password string, padded bool) string {
	enc := base64.RawURLEncoding
	if padded {
		enc = base64.URLEncoding
	}
	params := url.Values{
		"remarks":   {enc.EncodeToString([]byte(name))},
		"group":     {enc.EncodeToString([]byte("fixture"))},
		"obfsparam": {""}, "protoparam": {""}, "udpport": {"0"}, "uot": {"1"},
	}
	raw := "fixture.invalid:443:origin:aes-128-cfb:plain:" + enc.EncodeToString([]byte(password)) + "/?" + params.Encode()
	return "ssr://" + enc.EncodeToString([]byte(raw))
}

func TestNativeAndEncodedNativeProfilesPreserveEveryAuthoredByte(t *testing.T) {
	fixture := []byte("# do not rewrite authored config\nmode: global\nproxies:\n  - {name: fixture, type: ss, server: fixture.invalid, port: 443, cipher: aes-128-gcm, password: fixture}\nrules:\n  - MATCH,DIRECT\n")
	output, changed, err := normalizeSubscriptionBytes(fixture)
	if err != nil || changed || !bytes.Equal(output, fixture) {
		t.Fatal("native profile changed")
	}
	encoded := []byte(base64.RawURLEncoding.EncodeToString(fixture))
	output, changed, err = normalizeSubscriptionBytes(encoded)
	if err != nil || !changed || !bytes.Equal(output, fixture) {
		t.Fatal("encoded native profile did not retain authored bytes")
	}
}

func TestSSRSubscriptionImportBase64AndPlainFullStaging(t *testing.T) {
	// Same observed structure (four SSR entries) using entirely test credentials.
	passwords := []string{"alpha:fixture", "béta:test", "gamma+fixture", "delta fixture"}
	lines := []string{ssrFixture("Node 1", passwords[0], false), ssrFixture("Node 2", passwords[1], true),
		ssrFixture("Node 1", passwords[2], false), ssrFixture("Node 1-01", passwords[3], true)}
	plain := []byte("\ufeff# fixture\n" + strings.Join(lines, "\r\n") + "\n")
	for _, data := range [][]byte{plain, []byte(base64.StdEncoding.EncodeToString(plain)),
		[]byte(base64.RawURLEncoding.EncodeToString(plain))} {
		dir := t.TempDir()
		path := filepath.Join(dir, "config.yaml")
		if err := os.WriteFile(path, data, 0600); err != nil {
			t.Fatal(err)
		}
		// The same primary staging entrypoint used by downloaded HTTPS and local files.
		if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
			t.Fatal("SSR fixture import rejected:", err)
		}
		actual, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		raw, err := MC.UnmarshalRawConfig(actual)
		if err != nil || len(raw.Proxy) != 4 || len(raw.ProxyGroup) != 1 {
			t.Fatal("SSR config has incorrect structure")
		}
		seen := map[string]bool{}
		for i, row := range raw.Proxy {
			name, _ := row["name"].(string)
			if name == "" || seen[name] {
				t.Fatal("label collision")
			}
			seen[name] = true
			if row["password"] != passwords[i] || row["type"] != "ssr" || row["server"] != "fixture.invalid" ||
				row["cipher"] != "aes-128-cfb" || row["protocol"] != "origin" || row["obfs"] != "plain" {
				t.Fatal("SSR fields changed by normalization")
			}
		}
		group := raw.ProxyGroup[0]
		if group["name"] != importSelector || group["type"] != "select" || !reflect.DeepEqual(raw.Rule, []string{"MATCH," + importSelector}) {
			t.Fatal("generated selector/rule is not the minimal manual policy")
		}
		patched, err := UnmarshalAndPatch(dir)
		if err != nil {
			t.Fatal(err)
		}
		profileLoadLock.Lock()
		cfg, err := parseLocked(patched)
		if err == nil {
			for _, row := range raw.Proxy {
				name := row["name"].(string)
				if cfg.Proxies[name] == nil || cfg.Proxies[name].Type() != C.ShadowsocksR {
					err = errors.New("missing SSR adapter")
					break
				}
			}
			discardUnappliedConfig(cfg)
		}
		profileLoadLock.Unlock()
		if err != nil {
			t.Fatal(err)
		}
		// No repeated conversion on load/validation of the normalized profile.
		again, changed, err := normalizeSubscriptionBytes(actual)
		if err != nil || changed || !bytes.Equal(again, actual) {
			t.Fatal("not idempotent")
		}
	}
}

func TestMixedStandardShareLinksConvertInOriginalOrder(t *testing.T) {
	vmess := base64.StdEncoding.EncodeToString([]byte(`{"ps":"vmess","add":"vm.example.com","port":"443","id":"11111111-1111-4111-8111-111111111111","aid":"0","net":"tcp","tls":"tls","scy":"auto"}`))
	lines := []string{
		"ss://aes-128-gcm:fixture@ss.example.com:443#PROXY",
		ssrFixture("legacy", "fixture", false),
		"vless://11111111-1111-4111-8111-111111111111@v.example.com:443?security=tls&sni=v.example.com&type=tcp#v",
		"trojan://fixture@t.example.com:443?sni=t.example.com#t",
		"hysteria2://fixture@h.example.com:443?sni=h.example.com#h",
		"anytls://fixture@a.example.com:443?sni=a.example.com#a",
		"vmess://" + vmess,
		"tuic://11111111-1111-4111-8111-111111111111:fixture@tuic.example.com:443?congestion_control=bbr&sni=tuic.example.com#tuic",
		"hysteria://h1.example.com:443?auth=fixture&peer=h1.example.com&upmbps=10&downmbps=10&protocol=udp#h1",
	}
	data, changed, err := normalizeSubscriptionBytes([]byte(strings.Join(lines, "\n")))
	if err != nil || !changed {
		t.Fatal("supported mixed list:", err)
	}
	raw, err := MC.UnmarshalRawConfig(data)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"ss", "ssr", "vless", "trojan", "hysteria2", "anytls", "vmess", "tuic", "hysteria"}
	if len(raw.Proxy) != len(want) {
		t.Fatal("missing rows")
	}
	for i, row := range raw.Proxy {
		if row["type"] != want[i] {
			t.Fatal("order/type changed")
		}
		if row["name"] == importSelector {
			t.Fatal("selector collision")
		}
	}
	// Re-check actual adapter construction and rule references with no traffic.
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "config.yaml"), data, 0600); err != nil {
		t.Fatal(err)
	}
	if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
		t.Fatal("converted profile did not validate:", err)
	}
}

func TestShareListFailsClosedAndNeverConvertsURLOrHTMLError(t *testing.T) {
	good := ssrFixture("one", "fixture", false)
	invalid := []string{
		good + "\nssr://broken!", good + "\nunknown://fixture", good + "\nhttps://example.com/config",
		good + "\nss://", good + "\nanytls://@empty.example.com:0", good + "\nss://aes-128-gcm:fixture@bad.example.com:99999",
	}
	for _, s := range invalid {
		for _, payload := range []string{s, base64.StdEncoding.EncodeToString([]byte(s))} {
			_, changed, err := normalizeSubscriptionBytes([]byte(payload))
			if changed || !errors.Is(err, errDownloadInvalid) {
				t.Fatal("partial or invalid list accepted")
			}
			if strings.Contains(err.Error(), "fixture") {
				t.Fatal("secret exposed in error")
			}
		}
	}
	for _, raw := range []string{"<html>access denied</html>", "https://example.com/config", `{"error":"expired"}`, ""} {
		out, changed, err := normalizeSubscriptionBytes([]byte(raw))
		if err != nil || changed || string(out) != raw {
			t.Fatal("non-subscription converted")
		}
	}
	dir := t.TempDir()
	path := filepath.Join(dir, "config.yaml")
	invalidBytes := []byte(invalid[0])
	if err := os.WriteFile(path, invalidBytes, 0600); err != nil {
		t.Fatal(err)
	}
	if err := normalizePrimarySubscription(path); !errors.Is(err, errDownloadInvalid) {
		t.Fatal("expected safe staging failure")
	}
	actual, _ := os.ReadFile(path)
	if !bytes.Equal(actual, invalidBytes) {
		t.Fatal("failed conversion touched original bytes")
	}
}

func TestConvertedNamesAreSafeAndAllTargetsExist(t *testing.T) {
	names := []string{"DIRECT", "GLOBAL", "", "A", "A", "A-01", "PROXY", "bad,name"}
	var lines []string
	for _, name := range names {
		lines = append(lines, ssrFixture(name, "fixture", false))
	}
	data, changed, err := normalizeSubscriptionBytes([]byte(strings.Join(lines, "\n")))
	if err != nil || !changed {
		t.Fatal(err)
	}
	var root struct {
		Proxies []map[string]any `json:"proxies"`
		Groups  []struct {
			Proxies []string `json:"proxies"`
		} `json:"proxy-groups"`
	}
	if err := json.Unmarshal(data, &root); err != nil {
		t.Fatal(err)
	}
	seen := map[string]bool{"DIRECT": true, "GLOBAL": true, "PROXY": true}
	for i, row := range root.Proxies {
		name := row["name"].(string)
		if name == "" || seen[name] || strings.Contains(name, ",") || root.Groups[0].Proxies[i] != name {
			t.Fatal("unsafe/colliding identity or reference")
		}
		seen[name] = true
	}
}
