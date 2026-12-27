package config

import (
	"encoding/json"
	"path/filepath"
	"strings"
	"testing"

	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	MT "github.com/metacubex/mihomo/tunnel"
)

const purposeFixture = `
mode: rule
proxies:
  - name: a
    type: anytls
    server: 127.0.0.1
    port: 443
    password: fixture
  - name: b
    type: vless
    server: 127.0.0.1
    port: 444
    uuid: 11111111-1111-4111-8111-111111111111
proxy-providers:
  inline:
    type: inline
    payload:
      - name: provider-node
        type: anytls
        server: 127.0.0.1
        port: 446
        password: fixture
proxy-groups:
  - name: static
    type: select
    proxies: [a, b]
  - name: mixed
    type: select
    proxies: [a, DIRECT]
  - name: nested
    type: select
    proxies: [static]
  - name: dynamic
    type: select
    use: [inline]
  - name: auto
    type: url-test
    proxies: [a, b]
rules:
  - DOMAIN-SUFFIX,openai.com,REJECT
  - DOMAIN,www.netflix.com,DIRECT
  - MATCH,DIRECT
`

func parsedPurposeFixture(t *testing.T) (*config.RawConfig, *config.Config, map[string]string) {
	t.Helper()
	raw, err := config.UnmarshalRawConfig([]byte(purposeFixture))
	if err != nil {
		t.Fatal(err)
	}
	cfg, err := config.ParseRawConfig(raw)
	if err != nil {
		t.Fatal(err)
	}
	return raw, cfg, purposeGroupFingerprints(raw, cfg)
}

func TestPurposeOverlayPreservesAuthoredRulesAndOriginalMatching(t *testing.T) {
	_, cfg, fingerprints := parsedPurposeFixture(t)
	base := append([]C.Rule(nil), cfg.Rules...)
	unchanged, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{}, fingerprints)
	if err != nil || len(unchanged) != len(base) || unchanged[0] != base[0] {
		t.Fatal("inherit changed the subscription")
	}
	policy := PurposeRoutePolicy{Routes: []PurposeRoute{
		{Purpose: "streaming", Group: "static", Fingerprint: fingerprints["static"]},
		{Purpose: "ai", Group: "static", Fingerprint: fingerprints["static"]},
		{Purpose: "google", Group: "static", Fingerprint: fingerprints["static"]},
		{Purpose: "deepseek", Group: "static", Fingerprint: fingerprints["static"]},
		{Purpose: "hongguo", Group: "static", Fingerprint: fingerprints["static"]},
	}}
	got, err := buildPurposeOverlay(cfg, policy, fingerprints)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) <= len(base) || got[0] != base[0] || got[1] != base[1] || got[len(got)-1] != base[2] {
		t.Fatal("authored rule priority changed")
	}
	if len(cfg.Rules) != len(base) || cfg.Rules[2] != base[2] {
		t.Fatal("original config was mutated")
	}
	for host, want := range map[string]string{
		"api.openai.com": "REJECT", // explicitly configured security rule wins.
		"www.netflix.com": "DIRECT", // authored DIRECT wins.
		"api.netflix.com": "static",
		"gemini.google.com": "static",
		"www.google.com": "static",
		"api.deepseek.com": "static",
		"hongguoduanju.com": "static",
		"evilhongguoduanju.com": "DIRECT",
		"evilchatgpt.com": "DIRECT",
		"google.com.evil.example": "DIRECT",
		"": "DIRECT", // no domain known.
	} {
		chosen := ""
		metadata := &C.Metadata{Host: host}
		for _, rule := range got {
			if ok, target := rule.Match(metadata, C.RuleMatchHelper{}); ok {
				chosen = target
				break
			}
		}
		if chosen != want {
			t.Errorf("host %q chose %q, want %q", host, chosen, want)
		}
	}
	googleOnly, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{{Purpose: "google", Group: "static", Fingerprint: fingerprints["static"]}}}, fingerprints)
	if err != nil {
		t.Fatal(err)
	}
	for _, rule := range googleOnly[:len(googleOnly)-1] {
		if matched, target := rule.Match(&C.Metadata{Host: "gemini.google.com"}, C.RuleMatchHelper{}); matched && target == "static" {
			t.Fatal("enabling Google silently overrides disabled AI category")
		}
	}
}

func TestPurposeSelectorEligibilityAndRejection(t *testing.T) {
	_, cfg, fingerprints := parsedPurposeFixture(t)
	names := availablePurposeGroups(fingerprints)
	if len(names) != 3 || names[0] != "a" || names[1] != "b" || names[2] != "static" {
		t.Fatalf("unexpected validated groups %v", names)
	}
	for _, name := range []string{"", "missing", "mixed", "nested", "dynamic", "auto", "DIRECT", "GLOBAL"} {
		_, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{{Purpose: "ai", Group: name, Fingerprint: strings.Repeat("a",64)}}}, fingerprints)
		if err != errPurposeReselect {
			t.Fatalf("accepted unsupported target %q: %v", name, err)
		}
	}
	cfg.Controller.ExternalController = "127.0.0.1:9090"
	if _, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{{Purpose: "ai", Group: "static", Fingerprint: fingerprints["static"]}}}, fingerprints); err != errPurposeReselect {
		t.Fatal("accepted unverifiable externally replaceable rule configuration")
	}
}

func TestPurposePolicyIdentityAndReceipt(t *testing.T) {
	id := "12345678-1234-1234-1234-123456789abc"
	path := filepath.Join(t.TempDir(), id)
	_, cfg, fingerprints := parsedPurposeFixture(t)
	valid := `{"profileId":"`+id+`","revision":"42","routes":[{"purpose":"ai","group":"static","fingerprint":"`+fingerprints["static"]+`"}]}`
	policy, err := decodePurposePolicy(path, valid)
	if err != nil {
		t.Fatal(err)
	}
	for _, raw := range []string{
		`null`, `{}`, valid+`{}`,
		`{"profileId":"`+id+`","revision":"","routes":[]}`,
		`{"profileId":"`+id+`","revision":"42","routes":null}`,
		`{"profileId":"`+id+`","revision":"42","routes":[{"purpose":"ai","group":"a"},{"purpose":"ai","group":"b"}]}`,
		`{"profileId":"`+id+`","revision":"42","routes":[{"purpose":"unexpected","group":"a"}]}`,
		`{"profileId":"`+id+`","revision":"42","routes":[],"unknown":1}`,
	} {
		if _, err := decodePurposePolicy(path, raw); err != errPurposeInvalid {
			t.Fatalf("accepted invalid policy %s", raw)
		}
	}
	if _, err := decodePurposePolicy(filepath.Join(t.TempDir(), "other"), valid); err != errPurposeInvalid {
		t.Fatal("accepted wrong profile identity")
	}
	rules, err := buildPurposeOverlay(cfg, policy, fingerprints)
	if err != nil {
		t.Fatal(err)
	}
	cfg.Rules = rules
	oldMode := MT.Mode()
	oldRules, oldSubRules, oldRuleProviders := MT.UpdateRules(cfg.Rules, cfg.SubRules, cfg.RuleProviders)
	oldProxies, oldProviders := MT.UpdateProxies(cfg.Proxies, cfg.Providers)
	t.Cleanup(func() {
		MT.SetMode(oldMode)
		MT.UpdateRules(oldRules, oldSubRules, oldRuleProviders)
		MT.UpdateProxies(oldProxies, oldProviders)
		publishPurposeReceipt(PurposeRoutePolicy{Routes: []PurposeRoute{}}, nil, nil)
	})
	publishPurposeReceipt(policy, fingerprints, cfg)
	for mode, status := range map[MT.TunnelMode]string{MT.Rule: "applied", MT.Global: "inactive", MT.Direct: "inactive"} {
		MT.SetMode(mode)
		var receipt PurposeRouteReceipt
		if err := json.Unmarshal([]byte(QueryPurposeRoutes()), &receipt); err != nil || receipt.Status != status ||
			receipt.ProfileID != id || receipt.Revision != "42" || len(receipt.AvailableGroups) != 3 || receipt.GroupFingerprints["static"] != fingerprints["static"] {
			t.Fatalf("invalid receipt mode %s: %+v %v", mode, receipt, err)
		}
	}
	if err := LoadWithPurposeRoutes(path, `{}`); err != errPurposeInvalid {
		t.Fatal("invalid load did not reject")
	}
	var receipt PurposeRouteReceipt
	if err := json.Unmarshal([]byte(QueryPurposeRoutes()), &receipt); err != nil || receipt.Revision != "42" {
		t.Fatal("failed load changed the previous tagged receipt")
	}
}

func TestPurposeFingerprintSurvivesIdenticalReloadAndRejectsChangedMember(t *testing.T) {
	_, cfg, first := parsedPurposeFixture(t)
	raw, renewed, second := parsedPurposeFixture(t)
	if first["static"] == "" || first["static"] != second["static"] {
		t.Fatal("same static group configuration lost identity")
	}
	policy := PurposeRoutePolicy{Routes: []PurposeRoute{{Purpose: "ai", Group: "static", Fingerprint: first["static"]}}}
	if _, err := buildPurposeOverlay(renewed, policy, second); err != nil {
		t.Fatal("unchanged source refresh rejected", err)
	}
	raw.Proxy[0]["server"] = "127.0.0.2"
	changed, err := config.ParseRawConfig(raw)
	if err != nil {
		t.Fatal(err)
	}
	third := purposeGroupFingerprints(raw, changed)
	if third["a"] == "" || third["a"] == first["a"] || third["b"] != first["b"] {
		t.Fatal("node identity not scoped to its own declaration")
	}
	if third["static"] == "" || third["static"] == first["static"] {
		t.Fatal("changed endpoint reused old fingerprint")
	}
	if _, err := buildPurposeOverlay(cfg, policy, third); err != errPurposeReselect {
		t.Fatal("stale target fingerprint accepted", err)
	}
}

func TestPurposePackDomainsAreDisjoint(t *testing.T) {
	if len(purposeOrder) != 16 || len(purposeDomains) != len(purposeOrder) {
		t.Fatal("catalog ID coverage changed")
	}
	for _, name := range purposeOrder {
		if len(purposeDomains[name]) == 0 {
			t.Fatal("empty category", name)
		}
		for _, member := range purposeDomains[name] {
			for otherName, otherRules := range purposeDomains {
				if otherName == name {
					continue
				}
				for _, other := range otherRules {
					if member.host == other.host ||
						(other.suffix && strings.HasSuffix(member.host, "."+other.host)) ||
						(member.suffix && strings.HasSuffix(other.host, "."+member.host)) {
						t.Errorf("overlapping packs %s:%s and %s:%s", name, member.host, otherName, other.host)
					}
				}
			}
		}
	}
}

func TestIndependentServiceNode(t *testing.T) {
	_, cfg, fps := parsedPurposeFixture(t)
	rules, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{
		{Purpose: "google", Group: "b", Fingerprint: fps["b"]},
	}}, fps)
	if err != nil {
		t.Fatal(err)
	}
	for _, rule := range rules {
		if matched, target := rule.Match(&C.Metadata{Host: "www.google.com"}, C.RuleMatchHelper{}); matched {
			if target != "b" {
				t.Fatalf("service reached %s, not b", target)
			}
			return
		}
	}
	t.Fatal("missing service rule")
}
