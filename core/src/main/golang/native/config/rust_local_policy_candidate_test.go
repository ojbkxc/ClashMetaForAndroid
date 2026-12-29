package config

import (
	"encoding/json"
	"reflect"
	"strings"
	"testing"
)

func rustCandidateRequest(input string) RustLocalPolicyPreparationRequest {
	return RustLocalPolicyPreparationRequest{ProfileID: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", Revision: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", SourceDigest: rustCandidateDigest([]byte(input))}
}
func TestRustLocalCandidatePartialRevalidation(t *testing.T) {
	raw := []byte(previewProfile)
	req := rustCandidateRequest(previewProfile)
	fps := rustTestFingerprints(t, previewProfile)
	req.Websites = []PurposeRoute{
		{Purpose: "ai", Group: "Routes", Fingerprint: fps["Routes"]},
		{Purpose: "openai", Group: "Test", Fingerprint: strings.Repeat("0", 64)},
		{Purpose: "website:site.example.org", Group: "Test", Fingerprint: fps["Test"]},
		{Purpose: "unknown", Group: "Test", Fingerprint: fps["Test"]},
	}
	req.Apps = []RustLocalPolicyAppCandidate{
		{PackageName: "com.example.valid", UID: 10041, Target: "Test", Fingerprint: fps["Test"]},
		{PackageName: "com.example.bad", UID: 10042, Target: "DIRECT", Fingerprint: fps["Test"]},
		{PackageName: "com.example.dupe1", UID: 10043, Target: "Test", Fingerprint: fps["Test"]},
		{PackageName: "com.example.dupe2", UID: 10043, Target: "Test", Fingerprint: fps["Test"]},
	}
	got := PrepareRustLocalPolicyCandidate(raw, req)
	if !got.OK || got.Error != "" || got.SourceDigest != req.SourceDigest || got.RuntimeDigest != rustCandidateDigest([]byte(got.YAML)) || got.ProfileID != req.ProfileID || got.Revision != req.Revision || string(raw) != previewProfile {
		t.Fatalf("preparation identity or source changed: %s", got.Error)
	}
	if !reflect.DeepEqual(got.WebsiteStatus, []string{"prepared", "needs_reselect", "prepared", "invalid"}) || !reflect.DeepEqual(got.AppStatus, []string{"prepared", "needs_reselect", "identity_unverified", "identity_unverified"}) {
		t.Fatal("per-row classification changed")
	}
	if len(got.AppliedApps) != 1 || got.AppliedApps[0] != req.Apps[0] {
		t.Fatal("invalid app bindings entered runtime candidate")
	}
	if got.Targets["Test"].Type != "anytls" || !reflect.DeepEqual(got.Targets["Test"].Members, []string{}) || got.Targets["Routes"].Type != "select" || !reflect.DeepEqual(got.Targets["Routes"].Members, []string{"Test"}) || got.Targets["Routes"].Fingerprint != fps["Routes"] {
		t.Fatal("catalogue lost target identity")
	}
	wantHead := []RustLocalPolicyExpectedRule{{"DomainSuffix", "example.invalid", "Routes"}, {"Domain", "site.example.org", "Test"}}
	wantTail := []RustLocalPolicyExpectedRule{{"AND", "((Uid,10041) && (ProcessName,com.example.valid))", "Test"}, {"Match", "", "REJECT"}}
	if len(got.Expected) <= 4 || !reflect.DeepEqual(got.Expected[:2], wantHead) || !reflect.DeepEqual(got.Expected[len(got.Expected)-2:], wantTail) {
		t.Fatal("priority changed")
	}
	for _, r := range got.Expected {
		if r.Payload == "openai.com" || r.Payload == "chatgpt.com" {
			t.Fatal("stale explicitly selected child inherited another target")
		}
	}
}
func TestRustLocalCandidateDuplicateWebsitesAndPackages(t *testing.T) {
	req := rustCandidateRequest(previewProfile)
	fps := rustTestFingerprints(t, previewProfile)
	req.Websites = []PurposeRoute{{Purpose: "website:one.example.org", Group: "Test", Fingerprint: fps["Test"]}, {Purpose: "website:one.example.org", Group: "Routes", Fingerprint: fps["Routes"]}, {Purpose: "website:two.example.org", Group: "Test", Fingerprint: fps["Test"]}}
	req.Apps = []RustLocalPolicyAppCandidate{{"com.example.same", 10001, "Test", fps["Test"]}, {"COM.EXAMPLE.SAME", 10002, "Test", fps["Test"]}}
	got := PrepareRustLocalPolicyCandidate([]byte(previewProfile), req)
	if !got.OK || !reflect.DeepEqual(got.WebsiteStatus, []string{"invalid", "invalid", "prepared"}) || !reflect.DeepEqual(got.AppStatus, []string{"identity_unverified", "identity_unverified"}) || len(got.AppliedApps) != 0 || len(got.Expected) != 3 || got.Expected[1].Payload != "two.example.org" {
		t.Fatalf("duplicate first/last wins or lost unrelated valid policy: %s", got.Error)
	}
}
func TestRustLocalCandidateSourceModeAndWire(t *testing.T) {
	req := rustCandidateRequest(previewProfile)
	changed := strings.Replace(previewProfile, "test-only", "new-fixture", 1)
	rejected := PrepareRustLocalPolicyCandidate([]byte(changed), req)
	if rejected.OK || rejected.Error != "purpose_routes_source_changed" || rejected.YAML != "" || len(rejected.Targets) != 0 || len(rejected.Expected) != 0 {
		t.Fatal("stale source accepted")
	}
	for _, input := range []string{strings.Replace(previewProfile, "mode: rule\n", "", 1), strings.Replace(previewProfile, "mode: rule", "mode: global", 1)} {
		req = rustCandidateRequest(input)
		got := PrepareRustLocalPolicyCandidate([]byte(input), req)
		mode := "rule"
		if strings.Contains(input, "mode: global") {
			mode = "global"
		}
		if !got.OK || got.Mode != mode || len(got.Expected) != 2 {
			t.Fatalf("raw default or explicit mode changed: %s", got.Error)
		}
		wire, err := json.Marshal(got)
		if err != nil {
			t.Fatal("wire encode")
		}
		var decoded map[string]json.RawMessage
		if json.Unmarshal(wire, &decoded) != nil || len(decoded["expected"]) == 0 || len(decoded["targets"]) == 0 || len(decoded["runtimeDigest"]) == 0 || string(decoded["websiteStatus"]) != "[]" || string(decoded["appStatus"]) != "[]" || string(decoded["appliedApps"]) != "[]" {
			t.Fatal("wire missing required arrays or identity")
		}
		var yaml string
		if json.Unmarshal(decoded["yaml"], &yaml) != nil || yaml != got.YAML {
			t.Fatal("wire YAML must be exact UTF8 string, not base64")
		}
	}
	req = rustCandidateRequest(previewProfile)
	req.Revision = "invalid-revision"
	if got := PrepareRustLocalPolicyCandidate([]byte(previewProfile), req); got.OK || got.Error != "purpose_routes_invalid_policy" {
		t.Fatal("unbound revision accepted")
	}
}
func TestRustLocalCandidateRejectsOverflow(t *testing.T) {
	req := rustCandidateRequest(previewProfile)
	req.Apps = make([]RustLocalPolicyAppCandidate, maxRustAppBindings+1)
	if got := PrepareRustLocalPolicyCandidate([]byte(previewProfile), req); got.OK || got.Error != "purpose_routes_too_large" || got.YAML != "" {
		t.Fatal("app overflow silently truncated")
	}
	excessiveMembers := strings.Replace(previewProfile, "proxies: [Test]", "proxies: ["+strings.Repeat("Test,", maxRustPreparedMembership)+"Test]", 1)
	req = rustCandidateRequest(excessiveMembers)
	if got := PrepareRustLocalPolicyCandidate([]byte(excessiveMembers), req); got.OK || got.Error != "purpose_routes_too_large" {
		t.Fatalf("member overflow accepted: %s", got.Error)
	}
	excessiveRules := strings.Replace(previewProfile, "  - DOMAIN-SUFFIX,example.invalid,Routes\n", strings.Repeat("  - DOMAIN-SUFFIX,example.invalid,Routes\n", 16383), 1)
	req = rustCandidateRequest(excessiveRules)
	req.Websites = []PurposeRoute{{Purpose: "website:site.example.org", Group: "Test", Fingerprint: rustTestFingerprints(t, previewProfile)["Test"]}}
	if got := PrepareRustLocalPolicyCandidate([]byte(excessiveRules), req); got.OK || got.Error != "purpose_routes_too_large" || len(got.Expected) != 0 {
		t.Fatalf("total generated rule limit ignored: %s", got.Error)
	}
}
