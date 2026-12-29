package config

import (
	"encoding/json"
	"net"
	"path/filepath"
	"strings"
	"testing"

	"cfa/native/app"
	MProcess "github.com/metacubex/mihomo/component/process"
	C "github.com/metacubex/mihomo/constant"
	MT "github.com/metacubex/mihomo/tunnel"
)

const appPurposeProfile = "12345678-1234-1234-1234-123456789abc"
const appPurposeRevision = "98765432-9876-4321-9876-123456789abc"

func appPurposeMetadata(host string) *C.Metadata {
	return &C.Metadata{
		Host: host, Type: C.TUN, NetWork: C.TCP, Process: "com.example.spoof",
		RawSrcAddr: &net.TCPAddr{IP: net.IPv4(192, 0, 2, 1), Port: 40000},
		RawDstAddr: &net.TCPAddr{IP: net.IPv4(192, 0, 2, 2), Port: 443},
	}
}

func TestAppPurposeMatchesVerifiedOwnerAfterAuthoredAndWebsite(t *testing.T) {
	prevVersion := app.PlatformVersion()
	app.ApplyPlatformVersion(35)
	t.Cleanup(func() { app.ApplyPlatformVersion(prevVersion) })
	_, cfg, fp := parsedPurposeFixture(t)
	policy := PurposeRoutePolicy{ProfileID: appPurposeProfile, Revision: "1",
		Routes: []PurposeRoute{{Purpose: "google", Group: "static", Fingerprint: fp["static"]}},
		AppPolicy: &AppPurposePolicy{Revision: appPurposeRevision, Routes: []AppPurposeRoute{
			{PackageName: "com.example.one", UID: 10010, Group: "a", Fingerprint: fp["a"]},
			{PackageName: "com.example.two", UID: 10011, Group: "b", Fingerprint: fp["b"]},
			{PackageName: "com.example.stale", UID: 10012, Group: "b", Fingerprint: strings.Repeat("0", 64)},
		}},
	}
	rules, err := buildPurposeOverlay(cfg, policy, fp)
	if err != nil {
		t.Fatal(err)
	}
	cfg.Rules = rules
	rules, receipt := buildAppPurposeOverlay(cfg, policy, fp)
	if len(receipt.Routes) != 3 || receipt.Routes[0].Status != "applied" || receipt.Routes[1].Status != "applied" || receipt.Routes[2].Status != "invalid" {
		t.Fatal("incorrect entry receipts")
	}
	prevMode := MT.FindProcessMode()
	MT.SetFindProcessMode(MProcess.FindProcessStrict)
	t.Cleanup(func() {
		app.ApplyTunContext(nil, nil)
		MT.SetFindProcessMode(prevMode)
	})
	var uid = 10010
	calls := 0
	lookupsReady := true
	app.ApplyTunContext(func(int) bool { return true }, func(int, string, string) int { t.Fatal("legacy resolver invoked"); return -1 },
		func(protocol int, src, dst, profile, revision string) int {
			calls++
			if protocol != 6 || src != "192.0.2.1:40000" || dst != "192.0.2.2:443" || profile != appPurposeProfile || revision != appPurposeRevision {
				t.Fatal("owner guard identity mismatch")
			}
			if !lookupsReady {
				return -1
			}
			return uid
		})
	choose := func(m *C.Metadata) string {
		for _, r := range rules {
			if hit, target := r.Match(m, C.RuleMatchHelper{}); hit {
				return target
			}
		}
		return ""
	}
	for _, tc := range []struct{ host, want string }{{"api.openai.com", "REJECT"}, {"www.netflix.com", "DIRECT"}, {"www.google.com", "static"}} {
		if choose(appPurposeMetadata(tc.host)) != tc.want {
			t.Fatal("earlier rule priority lost")
		}
	}
	if calls != 0 {
		t.Fatal("app owner lookup before authored/website rules")
	}
	m := appPurposeMetadata("other.invalid")
	if choose(m) != "a" || calls != 1 || m.Uid != 0 || m.Process != "com.example.spoof" {
		t.Fatal("owner lookup or existing metadata semantics changed")
	}
	uid = 10011
	if choose(m) != "b" || calls != 2 {
		t.Fatal("second app not independently routed")
	}
	uid = 10012
	if choose(m) != "DIRECT" || calls != 3 {
		t.Fatal("stale app target did not remain unavailable")
	}
	lookupsReady = false
	uid = 10010
	if choose(m) != "DIRECT" || calls != 4 {
		t.Fatal("retired guard still matched")
	}
	lookupsReady = true
	MT.SetFindProcessMode(MProcess.FindProcessOff)
	if choose(m) != "DIRECT" || calls != 4 {
		t.Fatal("explicit process-off not honored")
	}
	MT.SetFindProcessMode(MProcess.FindProcessStrict)
	m.Type = C.INNER
	if choose(m) != "DIRECT" || calls != 4 {
		t.Fatal("inner traffic matched app rule")
	}
}

func TestAppPurposeInvalidBindingsAreLocalAndReceiptVerifiesLiveRules(t *testing.T) {
	prevVersion := app.PlatformVersion()
	app.ApplyPlatformVersion(35)
	t.Cleanup(func() { app.ApplyPlatformVersion(prevVersion) })
	_, cfg, fp := parsedPurposeFixture(t)
	policy := PurposeRoutePolicy{ProfileID: appPurposeProfile, Revision: "1", Routes: []PurposeRoute{},
		AppPolicy: &AppPurposePolicy{Revision: appPurposeRevision, Routes: []AppPurposeRoute{
			{PackageName: "com.example.one", UID: 10010, Group: "a", Fingerprint: fp["a"]},
			{PackageName: "com.example.dup1", UID: 10011, Group: "b", Fingerprint: fp["b"]},
			{PackageName: "com.example.dup2", UID: 10011, Group: "a", Fingerprint: fp["a"]},
			{PackageName: "com.example.bad", UID: 10012, Group: "DIRECT", Fingerprint: strings.Repeat("0", 64)},
		}}}
	off := cfg.General.FindProcessMode
	cfg.General.FindProcessMode = MProcess.FindProcessOff
	rules, receipt := buildAppPurposeOverlay(cfg, policy, fp)
	if len(rules) != len(cfg.Rules) || receipt.Routes[0].Status != "invalid" {
		t.Fatal("process-off changed native profile")
	}
	cfg.General.FindProcessMode = off
	rules, receipt = buildAppPurposeOverlay(cfg, policy, fp)
	if len(rules) != len(cfg.Rules)+1 || receipt.Routes[0].Status != "applied" {
		t.Fatal("valid app rule lost")
	}
	for _, r := range receipt.Routes[1:] {
		if r.Status != "invalid" {
			t.Fatal("untrusted app installed")
		}
	}
	cfg.Rules = rules
	oldRules, oldSub, oldProviders := MT.UpdateRules(cfg.Rules, cfg.SubRules, cfg.RuleProviders)
	oldProxy, oldProxyProviders := MT.UpdateProxies(cfg.Proxies, cfg.Providers)
	oldMode := MT.Mode()
	oldFind := MT.FindProcessMode()
	MT.SetMode(MT.Rule)
	MT.SetFindProcessMode(MProcess.FindProcessStrict)
	t.Cleanup(func() {
		MT.UpdateRules(oldRules, oldSub, oldProviders)
		MT.UpdateProxies(oldProxy, oldProxyProviders)
		MT.SetMode(oldMode)
		MT.SetFindProcessMode(oldFind)
	})
	validated := verifiedAppPurposeReceipt(cfg, receipt, fp)
	if validated.Routes[0].Status != "applied" {
		t.Fatal("actual installed native matcher not verified")
	}
	MT.SetMode(MT.Global)
	if verifiedAppPurposeReceipt(cfg, receipt, fp).Routes[0].Status != "inactive" {
		t.Fatal("global app rule not inactive")
	}
	MT.SetMode(MT.Rule)
	MT.UpdateRules(oldRules, oldSub, oldProviders)
	if verifiedAppPurposeReceipt(cfg, receipt, fp).Routes[0].Status != "invalid" {
		t.Fatal("missing native matcher falsely applied")
	}
	encoded, err := json.Marshal(PurposeRouteReceipt{PurposeRoutePolicy: policy, AppPolicy: receipt})
	if err != nil || strings.Count(string(encoded), "\"appPolicy\"") != 1 || !strings.Contains(string(encoded), "\"status\":\"applied\"") {
		t.Fatal("bad combined receipt")
	}
}

func TestAppPurposeDecodeAcceptsOptionalPolicy(t *testing.T) {
	raw := `{"profileId":"` + appPurposeProfile + `","revision":"1","routes":[],"appPolicy":{"revision":"` + appPurposeRevision + `","routes":[]}}`
	policy, err := decodePurposePolicy(filepath.Join(t.TempDir(), appPurposeProfile), raw)
	if err != nil || policy.AppPolicy == nil || policy.AppPolicy.Revision != appPurposeRevision {
		t.Fatal("app overlay did not decode")
	}
}

func TestMalformedAppPolicyCannotRejectValidWebsitePolicy(t *testing.T) {
	raw := `{"profileId":"` + appPurposeProfile + `","revision":"1","routes":[{"purpose":"google","group":"static","fingerprint":"` + strings.Repeat("a", 64) + `"}],"appPolicy":{"revision":7,"routes":"bad"}}`
	policy, err := decodePurposePolicy(filepath.Join(t.TempDir(), appPurposeProfile), raw)
	if err != nil || policy.AppPolicy != nil || len(policy.Routes) != 1 || policy.Routes[0].Purpose != "google" {
		t.Fatal("malformed app scope rejected website policy")
	}
}

func TestAppPurposeCanEditRequiresActualRuleModeOwnerAndTarget(t *testing.T) {
	_, cfg, fp := parsedPurposeFixture(t)
	receipt := &AppPurposeReceipt{Revision: appPurposeRevision, Routes: []AppPurposeRouteReceipt{}}
	oldRules, oldSub, oldProviders := MT.UpdateRules(cfg.Rules, cfg.SubRules, cfg.RuleProviders)
	oldProxy, oldProxyProviders := MT.UpdateProxies(cfg.Proxies, cfg.Providers)
	oldMode := MT.Mode()
	oldFind := MT.FindProcessMode()
	oldSDK := app.PlatformVersion()
	MT.SetMode(MT.Rule)
	MT.SetFindProcessMode(MProcess.FindProcessStrict)
	app.ApplyPlatformVersion(35)
	app.ApplyTunContext(nil, nil)
	t.Cleanup(func() {
		MT.UpdateRules(oldRules, oldSub, oldProviders)
		MT.UpdateProxies(oldProxy, oldProxyProviders)
		MT.SetMode(oldMode)
		MT.SetFindProcessMode(oldFind)
		app.ApplyPlatformVersion(oldSDK)
		app.ApplyTunContext(nil, nil)
	})
	canEdit := func() bool { return verifiedAppPurposeReceipt(cfg, receipt, fp).CanEdit }
	if canEdit() {
		t.Fatal("no actual owner callback")
	}
	app.ApplyTunContext(func(int) bool { return true }, nil, func(int, string, string, string, string) int { return -1 })
	if !canEdit() {
		t.Fatal("empty enabled app policy cannot add")
	}
	app.ApplyPlatformVersion(28)
	if canEdit() {
		t.Fatal("legacy SDK offered editing")
	}
	app.ApplyPlatformVersion(35)
	MT.SetMode(MT.Global)
	if canEdit() {
		t.Fatal("global mode offered app rule edit")
	}
	MT.SetMode(MT.Rule)
	MT.SetFindProcessMode(MProcess.FindProcessOff)
	if canEdit() {
		t.Fatal("process-off offered app rule edit")
	}
	MT.SetFindProcessMode(MProcess.FindProcessStrict)
	if verifiedAppPurposeReceipt(cfg, receipt, map[string]string{}).CanEdit {
		t.Fatal("no target offered editing")
	}
	MT.UpdateRules(oldRules, oldSub, oldProviders)
	if canEdit() {
		t.Fatal("stale rules offered editing")
	}
}
