package config

import (
	"go.yaml.in/yaml/v3"
	"reflect"
	"strings"
	"testing"
)

func rustTestFingerprints(t *testing.T, input string) map[string]string {
	t.Helper()
	_, top, reason := rustCheckedLocalDocument([]byte(input))
	if reason != "" {
		t.Fatal(reason)
	}
	return rustLocalTargetFingerprints(top)
}

func TestRustPreparedLocalPolicyOrderAndReceipt(t *testing.T) {
	original := []byte(previewProfile)
	fps := rustTestFingerprints(t, previewProfile)
	if fps["Test"] == "" || fps["Routes"] == "" || fps["DIRECT"] != "" {
		t.Fatal("target eligibility")
	}
	policy, reason := rustPrepareLocalPolicy(original, []PurposeRoute{{Purpose: "website:site.example.org", Group: "Routes", Fingerprint: fps["Routes"]}}, []rustVerifiedAppBinding{{Package: "com.example.app", UID: 10001, Target: "Test", Fingerprint: fps["Test"]}})
	if reason != "" {
		t.Fatal(reason)
	}
	if string(original) != previewProfile {
		t.Fatal("original document mutated")
	}
	var output struct {
		Rules   []string        `yaml:"rules"`
		Strict  bool            `yaml:"strict"`
		Notes   bool            `yaml:"connection-notes"`
		Logbook map[string]bool `yaml:"logbook"`
		Ledger  map[string]bool `yaml:"traffic-ledger"`
	}
	if err := yaml.Unmarshal(policy.YAML, &output); err != nil {
		t.Fatal("generated YAML invalid")
	}
	want := []string{"DOMAIN-SUFFIX,example.invalid,Routes", "DOMAIN,site.example.org,Routes", "AND,((UID,10001),(PROCESS-NAME,com.example.app)),Test", "MATCH,REJECT"}
	if !reflect.DeepEqual(output.Rules, want) {
		t.Fatal("rule priority or generated grammar changed")
	}
	if !output.Strict || output.Notes || output.Logbook == nil || output.Logbook["enable"] || output.Ledger == nil || output.Ledger["enable"] {
		t.Fatal("privacy/strict guard lost")
	}
	expected := []rustExpectedRule{{"DomainSuffix", "example.invalid", "Routes"}, {"Domain", "site.example.org", "Routes"}, {"AND", "((Uid,10001) && (ProcessName,com.example.app))", "Test"}, {"Match", "", "REJECT"}}
	if !reflect.DeepEqual(policy.Expected, expected) {
		t.Fatal("expected live receipt does not describe emitted rules")
	}
}

func TestRustLocalTargetsStableAndCredentialBound(t *testing.T) {
	a := rustTestFingerprints(t, previewProfile)
	same := rustTestFingerprints(t, strings.Replace(previewProfile, "mode: rule\n", "mode: rule\n# harmless display comment\n", 1))
	if !reflect.DeepEqual(a, same) {
		t.Fatal("harmless refresh changed identity")
	}
	changed := strings.Replace(previewProfile, "password: test-only", "password: rotated-fixture", 1)
	b := rustTestFingerprints(t, changed)
	if a["Test"] == b["Test"] || a["Routes"] == b["Routes"] {
		t.Fatal("credential change did not invalidate selected target")
	}
	_, reason := rustPrepareLocalPolicy([]byte(changed), nil, []rustVerifiedAppBinding{{"com.example.app", 10001, "Routes", a["Routes"]}})
	if reason != "purpose_routes_needs_reselect" {
		t.Fatal("stale target accepted")
	}
	auto := rustTestFingerprints(t, strings.Replace(previewProfile, "type: select", "type: fallback", 1))
	if auto["Routes"] != "" {
		t.Fatal("dynamic group exposed as selectable target")
	}
}

func TestRustLocalPolicyAuthoredProcessStillUnsupported(t *testing.T) {
	input := strings.Replace(previewProfile, "  - MATCH,REJECT", "  - PROCESS-NAME,com.example.app,Test\n  - MATCH,REJECT", 1)
	if reason := rustProfileFields([]byte(input)); reason != "rules" {
		t.Fatal("external process-rule admission was widened")
	}
	fps := rustTestFingerprints(t, previewProfile)
	cases := [][]rustVerifiedAppBinding{
		{{"com.example.*,Test", 10001, "Test", fps["Test"]}},
		{{"com.example.app", 1, "Test", fps["Test"]}},
		{{"com.example.app", 10001, "Test", fps["Test"]}, {"com.example.other", 10001, "Test", fps["Test"]}},
		{{"com.example.app", 10001, "Test", fps["Test"]}, {"COM.EXAMPLE.APP", 10002, "Test", fps["Test"]}},
		{{"com.example.app", 10001, "DIRECT", fps["Test"]}},
	}
	for i, apps := range cases {
		p, reason := rustPrepareLocalPolicy([]byte(previewProfile), nil, apps)
		if reason == "" || len(p.YAML) != 0 {
			t.Errorf("unsafe binding %d compiled", i)
		}
	}
}

// The ASCII requirement applies to native match predicates, not display names
// or a non-ASCII routing target. Node/group names must survive unchanged.
func TestRustLocalPolicyChineseTargetsAndNativeCaseBoundary(t *testing.T) {
	chinese := strings.NewReplacer("Test", "香港线路1", "Routes", "香港手选").Replace(previewProfile)
	fps := rustTestFingerprints(t, chinese)
	prepared, reason := rustPrepareLocalPolicy(
		[]byte(chinese), nil,
		[]rustVerifiedAppBinding{{Package: "com.example.app", UID: 10001, Target: "香港线路1", Fingerprint: fps["香港线路1"]}},
	)
	if reason != "" || len(prepared.Expected) != 3 ||
		prepared.Expected[0].Proxy != "香港手选" ||
		prepared.Expected[1].Proxy != "香港线路1" {
		t.Fatal("valid Chinese node/group names did not survive the expected receipt")
	}
	var runtime struct {
		Rules []string `yaml:"rules"`
	}
	if yaml.Unmarshal(prepared.YAML, &runtime) != nil ||
		!reflect.DeepEqual(runtime.Rules, []string{
			"DOMAIN-SUFFIX,example.invalid,香港手选",
			"AND,((UID,10001),(PROCESS-NAME,com.example.app)),香港线路1",
			"MATCH,REJECT",
		}) {
		t.Fatal("valid Chinese node/group names did not survive the candidate")
	}

	nonASCII := strings.Replace(chinese, "DOMAIN-SUFFIX,example.invalid,香港手选", "DOMAIN-SUFFIX,示例.invalid,香港手选", 1)
	rejected, reason := rustPrepareLocalPolicy([]byte(nonASCII), nil, nil)
	if reason != "purpose_routes_unsupported" || len(rejected.YAML) != 0 || len(rejected.Expected) != 0 {
		t.Fatal("unverified non-ASCII native matching predicate accepted")
	}
}

func TestRustLocalPolicyCanonicalMappingOrder(t *testing.T) {
	first := rustTestFingerprints(t, previewProfile)
	baseline := "{name: Test, type: anytls, server: example.invalid, port: 443, password: test-only, sni: example.invalid}"
	shuffled := "{password: 'test-only', port: 443, name: Test, sni: example.invalid, server: example.invalid, type: anytls}"
	reordered := strings.Replace(previewProfile, baseline, shuffled, 1)
	if reordered == previewProfile || !reflect.DeepEqual(first, rustTestFingerprints(t, reordered)) {
		t.Fatal("harmless mapping order or string quoting changed target identity")
	}
}
