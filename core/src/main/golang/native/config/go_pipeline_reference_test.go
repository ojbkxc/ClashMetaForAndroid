package config

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"sort"
	"strings"
	"testing"

	MC "github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	_ "github.com/metacubex/mihomo/hub/executor" // parser linkname; no ApplyConfig
)

type parityManifest struct {
	SchemaVersion int                  `json:"schemaVersion"`
	Cases         []parityManifestCase `json:"cases"`
}

type parityManifestCase struct {
	ID             string `json:"id"`
	File           string `json:"file"`
	Stage          string `json:"stage"`
	ExpectGoAccept bool   `json:"expect_go_accept"`
	SHA256         string `json:"sha256"`
	Bytes          int    `json:"bytes"`
}

type parityGoldenFile struct {
	SchemaVersion int                          `json:"schemaVersion"`
	Cases         map[string]goPipelineSummary `json:"cases"`
}

type goPipelineSummary struct {
	Accepted                 bool     `json:"accepted"`
	SourceBytesUnchanged     bool     `json:"source_bytes_unchanged"`
	ProxyCount               int      `json:"proxy_count"`
	ProxyTypes               []string `json:"proxy_types"`
	GroupCount               int      `json:"group_count"`
	MaterializedGroupMembers int      `json:"materialized_group_members"`
	RuleCount                int      `json:"rule_count"`
	DNSEffectiveEnabled      bool     `json:"dns_effective_enabled"`
	DNSHasSystemEntry        bool     `json:"dns_has_system_entry"`
	DNSProxyNameserverCount  int      `json:"dns_proxy_nameserver_count"`
	SnifferEnabled           bool     `json:"sniffer_enabled"`
	HasProviders             bool     `json:"has_providers"`
}

func evaluateGoPipelineReference(t *testing.T, source []byte) goPipelineSummary {
	t.Helper()
	profileDir := t.TempDir()
	configPath := filepath.Join(profileDir, "config.yaml")
	if err := os.WriteFile(configPath, source, 0600); err != nil {
		t.Fatalf("stage config.yaml: %v", err)
	}
	rejected := goPipelineSummary{ProxyTypes: []string{}}
	if err := normalizePrimarySubscription(configPath); err != nil {
		return rejected
	}
	staged, err := os.ReadFile(configPath)
	if err != nil {
		t.Fatalf("read staged config.yaml: %v", err)
	}
	raw, err := UnmarshalAndPatch(profileDir)
	if err != nil {
		return rejected
	}
	if err := validatePrimaryImportAuthentication(raw); err != nil {
		return rejected
	}
	cfg, err := MC.ParseRawConfig(raw)
	if err != nil {
		return rejected
	}
	defer discardUnappliedConfig(cfg)

	typeSet := make(map[string]struct{}, len(raw.Proxy))
	for _, p := range raw.Proxy {
		if kind := strings.ToLower(getStringField(p, "type")); kind != "" {
			typeSet[kind] = struct{}{}
		}
	}
	proxyTypes := make([]string, 0, len(typeSet))
	for kind := range typeSet {
		proxyTypes = append(proxyTypes, kind)
	}
	sort.Strings(proxyTypes)

	materializedMembers := 0
	for _, g := range raw.ProxyGroup {
		gName := getStringField(g, "name")
		groupProxy := cfg.Proxies[gName]
		if groupProxy == nil {
			t.Fatalf("parsed config missing proxy group %q", gName)
		}
		info, err := groupProxy.Adapter().MarshalJSON()
		if err != nil {
			t.Fatalf("marshal group %q: %v", gName, err)
		}
		var projected struct {
			All []string `json:"all"`
		}
		if err := json.Unmarshal(info, &projected); err != nil {
			t.Fatalf("decode group %q projection: %v", gName, err)
		}
		materializedMembers += len(projected.All)
	}

	return goPipelineSummary{
		Accepted:                 true,
		SourceBytesUnchanged:     bytes.Equal(source, staged),
		ProxyCount:               len(raw.Proxy),
		ProxyTypes:               proxyTypes,
		GroupCount:               len(raw.ProxyGroup),
		MaterializedGroupMembers: materializedMembers,
		RuleCount:                len(raw.Rule),
		DNSEffectiveEnabled:      raw.DNS.Enable,
		DNSHasSystemEntry:        slices.Contains(raw.DNS.NameServer, "system://"),
		DNSProxyNameserverCount:  len(raw.DNS.ProxyServerNameserver),
		SnifferEnabled:           raw.Sniffer.Enable,
		HasProviders:             len(raw.ProxyProvider) > 0 || len(raw.RuleProvider) > 0,
	}
}

func TestGoPipelineReferenceCorpus(t *testing.T) {
	// Isolate override.json and session override from process state.
	home := t.TempDir()
	previousHome := C.Path.HomeDir()
	C.SetHomeDir(home)
	defer C.SetHomeDir(previousHome)
	ClearOverride(OverrideSlotSession)
	defer ClearOverride(OverrideSlotSession)

	parityDir := filepath.Join("..", "..", "..", "..", "..", "..", "tools", "parity")
	manifestBytes, err := os.ReadFile(filepath.Join(parityDir, "corpus", "manifest.json"))
	if err != nil {
		t.Fatalf("read parity manifest: %v", err)
	}
	var manifest parityManifest
	if err := json.Unmarshal(manifestBytes, &manifest); err != nil {
		t.Fatalf("decode parity manifest: %v", err)
	}
	goldenBytes, err := os.ReadFile(filepath.Join(parityDir, "go-reference-golden.json"))
	if err != nil {
		t.Fatalf("read go-reference-golden.json: %v", err)
	}
	var golden parityGoldenFile
	if err := json.Unmarshal(goldenBytes, &golden); err != nil {
		t.Fatalf("decode go-reference-golden.json: %v", err)
	}
	if len(manifest.Cases) == 0 {
		t.Fatal("parity manifest has no cases")
	}
	if len(golden.Cases) != len(manifest.Cases) {
		t.Fatalf("golden case count %d != manifest case count %d", len(golden.Cases), len(manifest.Cases))
	}

	for _, tc := range manifest.Cases {
		t.Run(tc.ID, func(t *testing.T) {
			source, err := os.ReadFile(filepath.Join(parityDir, "corpus", tc.File))
			if err != nil {
				t.Fatalf("read corpus file %s: %v", tc.File, err)
			}
			if len(source) != tc.Bytes {
				t.Fatalf("corpus %s byte length %d != manifest %d", tc.ID, len(source), tc.Bytes)
			}
			if gotHash := fmt.Sprintf("%x", sha256.Sum256(source)); gotHash != tc.SHA256 {
				t.Fatalf("corpus %s sha256 %s != manifest %s", tc.ID, gotHash, tc.SHA256)
			}
			want, ok := golden.Cases[tc.ID]
			if !ok {
				t.Fatalf("missing golden entry for %s", tc.ID)
			}
			if want.ProxyTypes == nil {
				want.ProxyTypes = []string{}
			}
			got := evaluateGoPipelineReference(t, source)
			if got.Accepted != tc.ExpectGoAccept {
				t.Fatalf("case %s accepted=%v != manifest expect_go_accept=%v", tc.ID, got.Accepted, tc.ExpectGoAccept)
			}
			if !reflect.DeepEqual(got, want) {
				gotJSON, _ := json.Marshal(got)
				wantJSON, _ := json.Marshal(want)
				t.Fatalf("Go reference drifted for %s:\n got: %s\nwant: %s", tc.ID, gotJSON, wantJSON)
			}
		})
	}
}

func TestGoPipelineOverrideAndProxyPatchReference(t *testing.T) {
	home := t.TempDir()
	previousHome := C.Path.HomeDir()
	C.SetHomeDir(home)
	defer C.SetHomeDir(previousHome)
	ClearOverride(OverrideSlotSession)
	defer ClearOverride(OverrideSlotSession)

	profileDir := t.TempDir()
	fixture := []byte(strings.Join([]string{
		"mode: rule",
		"proxies:",
		"  - {name: HY2, type: hy2, server: 192.0.2.51, port: 8443, password: 'pw', servername: hy2.example.invalid, obfs: plain, obfs-password: '', skip-cert-verify: false}",
		"  - {name: AT, type: AnyTLS, server: 192.0.2.52, port: 443, password: 'pw', servername: at.example.invalid, skip-cert-verify: false}",
		"proxy-groups:",
		"  - {name: Routes, type: select, proxies: [HY2, AT]}",
		"rules:",
		"  - 'MATCH,Routes'",
	}, "\n") + "\n")
	if err := os.WriteFile(filepath.Join(profileDir, "config.yaml"), fixture, 0600); err != nil {
		t.Fatal(err)
	}
	raw, err := UnmarshalAndPatch(profileDir)
	if err != nil {
		t.Fatalf("UnmarshalAndPatch failed: %v", err)
	}
	if !raw.DNS.Enable || !slices.Contains(raw.DNS.NameServer, "system://") || len(raw.DNS.ProxyServerNameserver) != 2 {
		t.Fatalf("missing built-in Android DNS defaults: enable=%v ns=%v node=%v", raw.DNS.Enable, raw.DNS.NameServer, raw.DNS.ProxyServerNameserver)
	}
	if raw.Proxy[0]["type"] != "hysteria2" || raw.Proxy[0]["sni"] != "hy2.example.invalid" {
		t.Fatalf("hy2 patch mismatch: %v", raw.Proxy[0])
	}
	if _, hasObfs := raw.Proxy[0]["obfs"]; hasObfs {
		t.Fatalf("hy2 plain obfs should be stripped: %v", raw.Proxy[0])
	}
	if _, hasObfsPw := raw.Proxy[0]["obfs-password"]; hasObfsPw {
		t.Fatalf("hy2 obfs-password should be stripped: %v", raw.Proxy[0])
	}
	if raw.Proxy[1]["type"] != "anytls" || raw.Proxy[1]["sni"] != "at.example.invalid" {
		t.Fatalf("anytls patch mismatch: %v", raw.Proxy[1])
	}
	cfg, err := MC.ParseRawConfig(raw)
	if err != nil {
		t.Fatalf("ParseRawConfig failed: %v", err)
	}
	defer discardUnappliedConfig(cfg)
}
