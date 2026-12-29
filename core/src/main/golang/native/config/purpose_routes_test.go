package config

import (
	"encoding/json"
	"path/filepath"
	"strconv"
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

func TestPurposeSharedTargetStillChecksEverySavedFingerprint(t *testing.T) {
	_, cfg, fingerprints := parsedPurposeFixture(t)
	policy := PurposeRoutePolicy{Routes: []PurposeRoute{
		{Purpose: "ai", Group: "static", Fingerprint: fingerprints["static"]},
		{Purpose: "google", Group: "static", Fingerprint: fingerprints["a"]},
	}}
	if _, err := buildPurposeOverlay(cfg, policy, fingerprints); err != errPurposeReselect {
		t.Fatal("a later binding with a stale fingerprint was accepted for an already validated group", err)
	}
	policy.Routes[1].Fingerprint = fingerprints["static"]
	if _, err := buildPurposeOverlay(cfg, policy, fingerprints); err != nil {
		t.Fatal("two valid bindings to the same target should compile", err)
	}
}

func TestPurposeOverlayInstalledRechecksEveryDistinctLiveTarget(t *testing.T) {
	_, cfg, fingerprints := parsedPurposeFixture(t)
	policy := PurposeRoutePolicy{Routes: []PurposeRoute{
		{Purpose: "ai", Group: "static", Fingerprint: fingerprints["static"]},
		{Purpose: "google", Group: "static", Fingerprint: fingerprints["static"]},
		{Purpose: "streaming", Group: "b", Fingerprint: fingerprints["b"]},
	}}
	rules, err := buildPurposeOverlay(cfg, policy, fingerprints)
	if err != nil {
		t.Fatal(err)
	}
	cfg.Rules = rules
	oldRules, oldSubRules, oldRuleProviders := MT.UpdateRules(cfg.Rules, cfg.SubRules, cfg.RuleProviders)
	oldProxies, oldProviders := MT.UpdateProxies(cfg.Proxies, cfg.Providers)
	t.Cleanup(func() {
		MT.UpdateRules(oldRules, oldSubRules, oldRuleProviders)
		MT.UpdateProxies(oldProxies, oldProviders)
	})
	if !purposeOverlayInstalled(cfg, policy) {
		t.Fatal("valid shared and distinct targets were rejected")
	}

	// Replace only a later distinct target; the previous validation must
	// never be reused either for a different name or across receipts.
	replacement := make(map[string]C.Proxy, len(cfg.Proxies))
	for name, proxy := range cfg.Proxies {
		replacement[name] = proxy
	}
	replacement["b"] = cfg.Proxies["a"]
	MT.UpdateProxies(replacement, cfg.Providers)
	if purposeOverlayInstalled(cfg, policy) {
		t.Fatal("stale distinct live target was accepted")
	}
	MT.UpdateProxies(cfg.Proxies, cfg.Providers)
	if !purposeOverlayInstalled(cfg, policy) {
		t.Fatal("restored identity remained stale")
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
	if len(purposeOrder) != 92 || len(purposeDomains) != len(purposeOrder) {
		t.Fatal("catalog ID coverage changed")
	}
	for _, name := range purposeOrder {
		if len(purposeDomains[name]) == 0 {
			t.Fatal("empty category", name)
		}
		if children, category := purposeChildren[name]; category {
			total := 0
			for _, child := range children {
				total += len(purposeDomains[child])
			}
			if total != len(purposeDomains[name]) {
				t.Fatal("category default is not exactly its children", name)
			}
			continue
		}
		for _, member := range purposeDomains[name] {
			for otherName, otherRules := range purposeDomains {
				if _, category := purposeChildren[otherName]; otherName == name || category {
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

func TestExpandedPurposeCatalogCompilesAndMatchesActualRules(t *testing.T) {
	_, cfg, fps := parsedPurposeFixture(t)
	// Every purpose compiles with an independently confirmed node; known subscription
	// security rules still win. This exercises every new category, not just its label.
	all := PurposeRoutePolicy{Routes: make([]PurposeRoute, 0, len(purposeOrder))}
	for _, name := range purposeOrder {
		all.Routes = append(all.Routes, PurposeRoute{Purpose: name, Group: "b", Fingerprint: fps["b"]})
	}
	rules, err := buildPurposeOverlay(cfg, all, fps)
	if err != nil {
		t.Fatal(err)
	}
	match := func(host string, rules []C.Rule) string {
		for _, rule := range rules {
			if ok, target := rule.Match(&C.Metadata{Host: host}, C.RuleMatchHelper{}); ok {
				return target
			}
		}
		return ""
	}
	for _, name := range purposeOrder {
		domain := purposeDomains[name][0]
		if name == "ai" || name == "openai" { // The first AI domain has an explicit subscription REJECT rule.
			domain = purposeDomains[name][1]
		}
		host := domain.host
		if domain.suffix {
			host = "probe." + host
		}
		if got := match(host, rules); got != "b" {
			t.Errorf("purpose %s (%s) matched %s, want b", name, host, got)
		}
		if got := match(host + ".example.invalid", rules); got != "DIRECT" {
			t.Errorf("lookalike %s matched %s", host, got)
		}
		if name == "google" {
			continue
		}
		single, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{{Purpose: name, Group: "b", Fingerprint: fps["b"]}}}, fps)
		if err != nil {
			t.Fatal(err)
		}
		if got := match(host, single); got != "b" {
			t.Errorf("isolated purpose %s did not route to selected node", name)
		}
		if got := match("www.google.com", single); got != "DIRECT" {
			t.Errorf("isolated purpose %s changed Google routing", name)
		}
	}
	if got := match("api.openai.com", rules); got != "REJECT" {
		t.Fatal("expanded overlay overrode subscription security rule")
	}
	if got := match("www.netflix.com", rules); got != "DIRECT" {
		t.Fatal("expanded overlay overrode subscription DIRECT rule")
	}
}

func TestExpandedPurposePolicyAcceptsAllEscapedTargetsWithinBound(t *testing.T) {
	id := "12345678-1234-1234-1234-123456789abc"
	policy := PurposeRoutePolicy{ProfileID: id, Revision: "42"}
	for _, name := range purposeOrder {
		policy.Routes = append(policy.Routes, PurposeRoute{
			Purpose: name, Group: strings.Repeat("\\", 256), Fingerprint: strings.Repeat("a", 64),
		})
	}
	raw, err := json.Marshal(policy)
	if err != nil {
		t.Fatal(err)
	}
	if len(raw) <= 16*1024 {
		t.Fatal("fixture must exceed historical policy bound")
	}
	got, err := decodePurposePolicy(filepath.Join(t.TempDir(), id), string(raw))
	if err != nil || len(got.Routes) != len(purposeOrder) {
		t.Fatalf("expanded policy rejected: %v", err)
	}
}

// Check explicit service settings win over category defaults, but never over
// an authored subscription security or direct rule. Removing an explicit
// setting restores the former default without changing siblings.
func TestGranularPurposeDefaultsAndIndependentOverrides(t *testing.T) {
	_, cfg, fps := parsedPurposeFixture(t)
	base := append([]C.Rule(nil), cfg.Rules...)
	parent := PurposeRoute{Purpose: "ai", Group: "a", Fingerprint: fps["a"]}
	child := PurposeRoute{Purpose: "claude", Group: "b", Fingerprint: fps["b"]}
	stream := PurposeRoute{Purpose: "streaming", Group: "a", Fingerprint: fps["a"]}
	video := PurposeRoute{Purpose: "netflix", Group: "b", Fingerprint: fps["b"]}
	check := func(routes []PurposeRoute, additions int, wants map[string]string) []C.Rule {
		t.Helper()
		rules, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: routes}, fps)
		if err != nil {
			t.Fatal(err)
		}
		if len(rules) != len(base)+additions || rules[0] != base[0] || rules[1] != base[1] || rules[len(rules)-1] != base[2] {
			t.Fatal("unexpected additions or changed authored rule identity/priority")
		}
		if len(cfg.Rules) != len(base) || cfg.Rules[0] != base[0] || cfg.Rules[1] != base[1] || cfg.Rules[2] != base[2] {
			t.Fatal("original subscription rules were mutated")
		}
		type key struct {
			kind    C.RuleType
			payload string
		}
		seen := make(map[key]bool)
		for _, rule := range rules[2 : len(rules)-1] {
			k := key{rule.RuleType(), rule.Payload()}
			if seen[k] {
				t.Fatalf("duplicate supplement %+v", k)
			}
			seen[k] = true
		}
		for host, want := range wants {
			got := ""
			for _, rule := range rules {
				if matched, target := rule.Match(&C.Metadata{Host: host}, C.RuleMatchHelper{}); matched {
					got = target
					break
				}
			}
			if got != want {
				t.Errorf("%q = %s, want %s", host, got, want)
			}
		}
		return rules
	}
	want := map[string]string{
		"api.openai.com": "REJECT", "chatgpt.com": "a", "oaistatic.com": "a", "api.anthropic.com": "b", "claude.ai": "b",
		"gemini.google.com": "a", "foo.gemini.google.com": "DIRECT", "generativelanguage.googleapis.com": "a", "foo.generativelanguage.googleapis.com": "DIRECT",
		"youtube.com": "a", "rr.googlevideo.com": "a", "www.netflix.com": "DIRECT", "api.netflix.com": "b", "disneyplus.com": "a",
		"evilyoutube.com": "DIRECT", "evilclaude.ai": "DIRECT", "chatgpt.com.example.invalid": "DIRECT", "other.googleapis.com": "DIRECT", "": "DIRECT",
	}
	forward := check([]PurposeRoute{parent, child, stream, video}, 20, want)
	reverse := check([]PurposeRoute{video, stream, child, parent}, 20, want)
	for i, rule := range forward {
		if other := reverse[i]; rule.RuleType() != other.RuleType() || rule.Payload() != other.Payload() || rule.Adapter() != other.Adapter() {
			t.Fatalf("policy order changed effective rule %d", i)
		}
	}
	check([]PurposeRoute{parent, stream}, 20, map[string]string{"claude.ai": "a", "api.netflix.com": "a"})
	check([]PurposeRoute{child, video}, 7, map[string]string{"claude.ai": "b", "chatgpt.com": "DIRECT", "gemini.google.com": "DIRECT", "youtube.com": "DIRECT", "api.netflix.com": "b", "disneyplus.com": "DIRECT"})
	check([]PurposeRoute{child}, 2, map[string]string{"claude.ai": "b", "chatgpt.com": "DIRECT"})
	check(nil, 0, map[string]string{"claude.ai": "DIRECT", "api.openai.com": "REJECT", "www.netflix.com": "DIRECT"})
	staleChild := child
	staleChild.Fingerprint = fps["a"]
	if _, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{parent, staleChild}}, fps); err != errPurposeReselect {
		t.Fatalf("stale explicit child was accepted: %v", err)
	}
	if _, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{parent, child, child}}, fps); err != errPurposeInvalid {
		t.Fatalf("duplicate explicit child was accepted: %v", err)
	}
}

func TestGranularPurposeDomainPartitionExactlyMatchesLegacy(t *testing.T) {
	leaves := map[string][]purposeDomain{
		"openai":     {{"openai.com", true}, {"chatgpt.com", true}, {"oaistatic.com", true}, {"oaiusercontent.com", true}},
		"claude":     {{"anthropic.com", true}, {"claude.ai", true}},
		"gemini":     {{"gemini.google.com", false}, {"aistudio.google.com", false}, {"generativelanguage.googleapis.com", false}},
		"youtube":    {{"youtube.com", true}, {"youtu.be", true}, {"youtube-nocookie.com", true}, {"googlevideo.com", true}, {"ytimg.com", true}},
		"netflix":    {{"netflix.com", true}, {"nflxvideo.net", true}, {"nflximg.net", true}, {"nflxext.com", true}, {"nflxso.net", true}},
		"disneyplus": {{"disneyplus.com", true}},
	}
	parents := map[string][]string{"ai": {"openai", "claude", "gemini"}, "streaming": {"youtube", "netflix", "disneyplus"}}
	check := func(name string, want []purposeDomain) {
		t.Helper()
		got := purposeDomains[name]
		if len(got) != len(want) {
			t.Fatalf("purpose %s scope length = %d, want %d", name, len(got), len(want))
		}
		for i := range want {
			if got[i] != want[i] {
				t.Fatalf("purpose %s domain %d = %+v, want %+v", name, i, got[i], want[i])
			}
		}
	}
	for name, domains := range leaves {
		check(name, domains)
	}
	if len(purposeChildren) != len(parents) {
		t.Fatal("additional category inheritance")
	}
	for name, children := range parents {
		if strings.Join(purposeChildren[name], ",") != strings.Join(children, ",") {
			t.Fatalf("category %s membership changed", name)
		}
		var legacy []purposeDomain
		for _, child := range children {
			legacy = append(legacy, leaves[child]...)
		}
		check(name, legacy)
	}
}

func TestCustomWebsiteHostCanonical(t *testing.T) {
	maximum := strings.Repeat("a", 63) + "." + strings.Repeat("b", 63) + "." + strings.Repeat("c", 63) + "." + strings.Repeat("d", 61)
	for _, host := range []string{"example.com", "www.example.com", "a-b.example.a1", "xn--fiqs8s.example.com", maximum} {
		if got, ok := customWebsiteHost("website:" + host); !ok || got != host {
			t.Fatalf("valid host %q rejected", host)
		}
	}
	invalid := []string{
		"", "example.com", "Website:example.com", "website:EXAMPLE.com", "website:example.COM", "website:",
		"website:example", "website:.example.com", "website:example.com.", "website:example..com", "website:-example.com", "website:example-.com",
		"website:example.c-om-", "website:example.-com", "website:example.123", "website:127.0.0.1", "website:[2001:db8::1]", "website:2001:db8::1",
		"website:*.example.com", "website:https://example.com", "website://example.com", "website:example.com:443", "website:example.com/a", "website:example.com?q=x", "website:example.com#x",
		"website:user@example.com", "website:example.com%2e", "website:example.com ", "website: example.com", "website:example.com\t", "website:example.com\n", "website:examp\x00le.com",
		"website:foo_bar.com", "website:例子.com", "website:example.com\\", "website:" + strings.Repeat("a", 64) + ".com", "website:" + maximum + "a",
	}
	for _, suffix := range []string{"local", "localhost", "internal", "lan", "home", "test", "invalid"} {
		invalid = append(invalid, "website:host."+suffix)
	}
	for _, id := range invalid {
		if got, ok := customWebsiteHost(id); ok {
			t.Fatalf("invalid ID %q accepted as %q", id, got)
		}
	}
}

func TestCustomWebsitePolicyBoundsAndUntrustedWire(t *testing.T) {
	_, cfg, fps := parsedPurposeFixture(t)
	id := "12345678-1234-1234-1234-123456789abc"
	path := filepath.Join(t.TempDir(), id)
	makePolicy := func(routes []PurposeRoute) PurposeRoutePolicy {
		return PurposeRoutePolicy{ProfileID: id, Revision: "42", Routes: routes}
	}
	base := make([]PurposeRoute, 0, len(purposeOrder))
	for _, name := range purposeOrder {
		base = append(base, PurposeRoute{Purpose: name, Group: "b", Fingerprint: fps["b"]})
	}
	custom := make([]PurposeRoute, 0, maxPurposeWebsites+1)
	for i := 0; i <= maxPurposeWebsites; i++ {
		custom = append(custom, PurposeRoute{Purpose: "website:h" + strconv.Itoa(i) + ".example.com", Group: "b", Fingerprint: fps["b"]})
	}
	valid := append(append([]PurposeRoute(nil), base...), custom[:maxPurposeWebsites]...)
	if len(valid) != 124 {
		t.Fatal("wrong total capacity", len(valid))
	}
	decode := func(policy PurposeRoutePolicy) (PurposeRoutePolicy, error) {
		encoded, err := json.Marshal(policy)
		if err != nil {
			t.Fatal(err)
		}
		return decodePurposePolicy(path, string(encoded))
	}
	policy, err := decode(makePolicy(valid))
	if err != nil || len(policy.Routes) != 124 || policy.Routes[92].Purpose != custom[0].Purpose {
		t.Fatalf("valid local policy rejected: %v", err)
	}
	rules, err := buildPurposeOverlay(cfg, policy, fps)
	if err != nil || len(rules) != len(cfg.Rules)+156+32 {
		t.Fatalf("unexpected maximal rule count: %d, %v", len(rules), err)
	}
	if len(purposeDomains) != 92 || len(purposeDomains[custom[0].Purpose]) != 0 {
		t.Fatal("custom data leaked into static catalog")
	}
	for _, routes := range [][]PurposeRoute{
		custom,
		append(append([]PurposeRoute(nil), valid...), custom[maxPurposeWebsites]),
		{custom[0], custom[0]}, {base[0], base[0]},
		{{Purpose: "website:Example.com", Group: "b", Fingerprint: fps["b"]}},
		{{Purpose: "website:example.com/path", Group: "b", Fingerprint: fps["b"]}},
		{{Purpose: "unknown", Group: "b", Fingerprint: fps["b"]}},
	} {
		if _, err := decode(makePolicy(routes)); err != errPurposeInvalid {
			t.Fatalf("invalid wire accepted: %v", err)
		}
		if _, err := buildPurposeOverlay(cfg, makePolicy(routes), fps); err != errPurposeInvalid {
			t.Fatalf("invalid native input accepted: %v", err)
		}
	}
	stale := custom[0]
	stale.Fingerprint = fps["a"]
	if _, err := buildPurposeOverlay(cfg, makePolicy([]PurposeRoute{stale}), fps); err != errPurposeReselect {
		t.Fatalf("stale custom target accepted: %v", err)
	}
	stale.Fingerprint = "invalid"
	if _, err := decode(makePolicy([]PurposeRoute{stale})); err != errPurposeInvalid {
		t.Fatalf("invalid fingerprint wire accepted: %v", err)
	}
	if _, err := buildPurposeOverlay(cfg, makePolicy([]PurposeRoute{stale}), fps); err != errPurposeReselect {
		t.Fatalf("invalid fingerprint accepted: %v", err)
	}
}

func TestCustomWebsiteOverlayExactOnlyAndAuthoredRulesWin(t *testing.T) {
	text := strings.Replace(purposeFixture, "  - MATCH,DIRECT", "  - DOMAIN-SUFFIX,example.net,static\n  - MATCH,DIRECT", 1)
	raw, err := config.UnmarshalRawConfig([]byte(text))
	if err != nil {
		t.Fatal(err)
	}
	cfg, err := config.ParseRawConfig(raw)
	if err != nil {
		t.Fatal(err)
	}
	fps := purposeGroupFingerprints(raw, cfg)
	base := append([]C.Rule(nil), cfg.Rules...)
	originalProxies := make(map[string]C.Proxy, len(cfg.Proxies))
	for name, proxy := range cfg.Proxies {
		originalProxies[name] = proxy
	}
	var routes = []PurposeRoute{{Purpose: "ai", Group: "a", Fingerprint: fps["a"]}, {Purpose: "streaming", Group: "a", Fingerprint: fps["a"]}}
	hosts := []string{"chatgpt.com", "gemini.google.com", "www.netflix.com", "api.openai.com", "app.example.net", "docs.example.com"}
	for _, host := range hosts {
		routes = append(routes, PurposeRoute{Purpose: "website:" + host, Group: "b", Fingerprint: fps["b"]})
	}
	build := func(input []PurposeRoute) []C.Rule {
		t.Helper()
		rules, err := buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: input}, fps)
		if err != nil {
			t.Fatal(err)
		}
		return rules
	}
	match := func(rules []C.Rule, host string) string {
		for _, rule := range rules {
			if ok, target := rule.Match(&C.Metadata{Host: host}, C.RuleMatchHelper{}); ok {
				return target
			}
		}
		return ""
	}
	rules := build(routes)
	if len(rules) != len(base)+20+len(hosts) {
		t.Fatal("incorrect overlay rule count")
	}
	for i := 0; i < len(base)-1; i++ {
		if rules[i] != base[i] {
			t.Fatal("authored rule lost identity or first priority", i)
		}
	}
	if rules[len(rules)-1] != base[len(base)-1] {
		t.Fatal("authored terminal MATCH was altered")
	}
	wantOrder := []string{"api.openai.com", "app.example.net", "chatgpt.com", "docs.example.com", "gemini.google.com", "www.netflix.com"}
	for i, host := range wantOrder {
		rule := rules[len(base)-1+i]
		if rule.RuleType() != C.Domain || rule.Payload() != host || rule.Adapter() != "b" {
			t.Fatalf("incorrect custom rule %d type/payload/target: %v", i, rule)
		}
	}
	want := map[string]string{
		"chatgpt.com": "b", "www.chatgpt.com": "a", "gemini.google.com": "b", "sub.gemini.google.com": "DIRECT",
		"docs.example.com": "b", "DOCS.EXAMPLE.COM": "b", "sub.docs.example.com": "DIRECT", "evildocs.example.com": "DIRECT", "docs.example.com.evil.invalid": "DIRECT",
		"api.openai.com": "REJECT", "www.netflix.com": "DIRECT", "api.netflix.com": "a", "app.example.net": "static", "sub.app.example.net": "static", "": "DIRECT",
	}
	for host, target := range want {
		if got := match(rules, host); got != target {
			t.Errorf("%q chose %s, want %s", host, got, target)
		}
	}
	reversed := append([]PurposeRoute(nil), routes...)
	for i, j := 0, len(reversed)-1; i < j; i, j = i+1, j-1 {
		reversed[i], reversed[j] = reversed[j], reversed[i]
	}
	other := build(reversed)
	for i, r := range rules {
		if r.RuleType() != other[i].RuleType() || r.Payload() != other[i].Payload() || r.Adapter() != other[i].Adapter() {
			t.Fatalf("input order changed compiled rule %d", i)
		}
	}
	var cleared []PurposeRoute
	for _, route := range routes {
		if route.Purpose != "website:chatgpt.com" {
			cleared = append(cleared, route)
		}
	}
	after := build(cleared)
	if len(after) != len(rules)-1 || match(after, "chatgpt.com") != "a" || match(after, "docs.example.com") != "b" || match(after, "api.openai.com") != "REJECT" {
		t.Fatal("clearing one custom did not restore only its former policy")
	}
	if len(cfg.Rules) != len(base) {
		t.Fatal("original rules modified")
	}
	for i, r := range base {
		if cfg.Rules[i] != r {
			t.Fatal("original rule changed", i)
		}
	}
	if len(cfg.Proxies) != len(originalProxies) {
		t.Fatal("proxy registry modified")
	}
	for name, proxy := range originalProxies {
		if cfg.Proxies[name] != proxy {
			t.Fatal("proxy identity changed", name)
		}
	}
}
