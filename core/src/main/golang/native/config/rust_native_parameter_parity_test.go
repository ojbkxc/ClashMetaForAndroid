package config

import (
	"bytes"
	"crypto/sha256"
	"fmt"
	"os"
	"path/filepath"
	"testing"

	MC "github.com/metacubex/mihomo/config"
	_ "github.com/metacubex/mihomo/hub/executor" // parser linkname; no ApplyConfig
)

func TestNativeParameterParityOnPinnedGo(t *testing.T) {
	shared := filepath.Join("..", "..", "..", "..", "..", "..", "platform", "rust-profile-import", "tests", "fixtures", "native_parameter_parity.yaml")
	source, err := os.ReadFile(shared)
	if err != nil {
		t.Fatal("shared synthetic fixture missing")
	}
	if fmt.Sprintf("%x", sha256.Sum256(source)) != "93c099c527f9bb7f63477fa689788d3f264c8ec2e80c97c52a6ed36fd3cc925f" {
		t.Fatal("shared synthetic fixture changed")
	}
	path := filepath.Join(t.TempDir(), "config.yaml")
	if err := os.WriteFile(path, source, 0600); err != nil {
		t.Fatal("fixture stage failed")
	}
	if err := normalizePrimarySubscription(path); err != nil {
		t.Fatal("Go normalize rejected")
	}
	observed, err := os.ReadFile(path)
	if err != nil || !bytes.Equal(observed, source) {
		t.Fatal("Go changed native source bytes")
	}
	raw, err := MC.UnmarshalRawConfig(observed)
	if err != nil || validatePrimaryImportAuthentication(raw) != nil || len(raw.Proxy) != 8 {
		t.Fatal("Go raw parse/auth failed")
	}
	if _, quoted := raw.Proxy[0]["hop-interval"].(string); quoted || fmt.Sprint(raw.Proxy[0]["hop-interval"]) != "0" || raw.Proxy[1]["hop-interval"] != "0" || raw.Proxy[2]["hop-interval"] != "15-30" {
		t.Fatal("hop interval scalar changed")
	}
	if raw.Proxy[3]["flow"] != "" || raw.Proxy[4]["flow"] != "" {
		t.Fatal("explicit flow disappeared")
	}
	if raw.Proxy[5]["disable-reuse"] != true || raw.Proxy[6]["disable-reuse"] != false {
		t.Fatal("reuse options changed")
	}
	if _, present := raw.Proxy[7]["disable-reuse"]; present {
		t.Fatal("absent reuse changed")
	}
	for _, i := range []int{0, 1, 2, 5, 6, 7} {
		if raw.Proxy[i]["password"] != "fixture:@/#?密" {
			t.Fatal("synthetic auth text changed")
		}
	}
	cfg, err := MC.ParseRawConfig(raw)
	if err != nil {
		t.Fatal("pinned Mihomo rejects shared fixture")
	}
	defer discardUnappliedConfig(cfg)
	for _, name := range []string{"HY2-zero", "HY2-quoted-zero", "HY2-range", "VL-ws-empty-flow", "VL-reality-empty-flow", "AT-no-reuse", "AT-reuse", "AT-default", "Routes"} {
		if cfg.Proxies[name] == nil {
			t.Fatal("actual parser missing node/group")
		}
	}
	if len(cfg.Rules) != 1 || cfg.Rules[0].Adapter() != "Routes" {
		t.Fatal("rule order/target changed")
	}
}

func TestSingBoxAnyTLSDurationParityOnPinnedGo(t *testing.T) {
	shared := filepath.Join("..", "..", "..", "..", "..", "..", "platform", "rust-profile-import", "tests", "fixtures", "singbox_anytls_durations.json")
	source, err := os.ReadFile(shared)
	if err != nil || fmt.Sprintf("%x", sha256.Sum256(source)) != "60a74f3ed1c21065a181bd696e7ebdf5dede3c4b4ece8529c8ecd7e3d572584e" {
		t.Fatal("shared synthetic duration fixture missing or changed")
	}
	path := filepath.Join(t.TempDir(), "config.yaml")
	if err := os.WriteFile(path, source, 0600); err != nil {
		t.Fatal("fixture stage failed")
	}
	if err := normalizePrimarySubscription(path); err != nil {
		t.Fatal("Go normalize rejected")
	}
	primary, err := os.ReadFile(path)
	if err != nil {
		t.Fatal("read converted fixture failed")
	}
	if err := normalizePrimarySubscription(path); err != nil {
		t.Fatal("Go repeat normalize rejected")
	}
	again, err := os.ReadFile(path)
	if err != nil || !bytes.Equal(primary, again) {
		t.Fatal("Go changed installed primary")
	}
	raw, err := MC.UnmarshalRawConfig(primary)
	if err != nil || validatePrimaryImportAuthentication(raw) != nil || len(raw.Proxy) != 2 {
		t.Fatal("Go raw parse/auth failed")
	}
	for i, want := range [][2]string{{"30", "60"}, {"120", "3600"}} {
		row := raw.Proxy[i]
		if fmt.Sprint(row["idle-session-check-interval"]) != want[0] || fmt.Sprint(row["idle-session-timeout"]) != want[1] ||
			row["password"] != "fixture:@/#?密" || row["skip-cert-verify"] != false ||
			row["sni"] != []string{"seconds.example.invalid", "minutes.example.invalid"}[i] || fmt.Sprint(row["min-idle-session"]) != fmt.Sprint(i+1) {
			t.Fatal("Go changed timer/auth/TLS")
		}
	}
	cfg, err := MC.ParseRawConfig(raw)
	if err != nil {
		t.Fatal("pinned Mihomo rejects converted duration fixture")
	}
	defer discardUnappliedConfig(cfg)
	if len(cfg.Rules) != 1 || cfg.Rules[0].Adapter() != "PROXY" {
		t.Fatal("rule order/target changed")
	}
	for _, name := range []string{"AT-seconds", "AT-long-units", "PROXY"} {
		if cfg.Proxies[name] == nil {
			t.Fatal("actual parser missing node/group")
		}
	}
}

func TestVlessEmptyExtraEncryptionOnPinnedGo(t *testing.T) {
	shared := filepath.Join("..", "..", "..", "..", "..", "..", "platform", "rust-profile-import", "tests", "fixtures", "vless_empty_encryption.yaml")
	source, err := os.ReadFile(shared)
	if err != nil || fmt.Sprintf("%x", sha256.Sum256(source)) != "8328be49146b12c463c7aecd6fba40dc9c0545c1bd8c96b9c023c420f99b133f" {
		t.Fatal("shared synthetic fixture missing or changed")
	}
	path := filepath.Join(t.TempDir(), "config.yaml")
	if err := os.WriteFile(path, source, 0600); err != nil || normalizePrimarySubscription(path) != nil {
		t.Fatal("Go normalize rejected")
	}
	observed, err := os.ReadFile(path)
	if err != nil || !bytes.Equal(source, observed) {
		t.Fatal("Go changed original native bytes")
	}
	raw, err := MC.UnmarshalRawConfig(observed)
	if err != nil || validatePrimaryImportAuthentication(raw) != nil || len(raw.Proxy) != 3 {
		t.Fatal("Go raw parse/auth failed")
	}
	if _, exists := raw.Proxy[0]["encryption"]; exists || raw.Proxy[1]["encryption"] != "none" || raw.Proxy[2]["encryption"] != "" {
		t.Fatal("Go changed authored encryption scalar")
	}
	for _, row := range raw.Proxy {
		if row["tls"] != true || row["skip-cert-verify"] != false || row["servername"] != "fixture.invalid" {
			t.Fatal("Go changed TLS fields")
		}
	}
	cfg, err := MC.ParseRawConfig(raw)
	if err != nil {
		t.Fatal("pinned Mihomo rejects shared fixture")
	}
	defer discardUnappliedConfig(cfg)
	for _, name := range []string{"VL-default", "VL-none", "VL-empty", "Routes"} {
		if cfg.Proxies[name] == nil {
			t.Fatal("actual parser missing node/group")
		}
	}
}
