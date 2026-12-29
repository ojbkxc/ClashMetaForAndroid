package config

import (
	"crypto/sha256"
	"encoding/hex"
	"go.yaml.in/yaml/v3"
	"sort"
	"strings"
)

const (
	maxRustPreparedGroups     = 4096
	maxRustPreparedMembership = 16384
)

type RustLocalPolicyAppCandidate struct {
	PackageName string `json:"packageName"`
	UID         int32  `json:"uid"`
	Target      string `json:"target"`
	Fingerprint string `json:"fingerprint"`
}
type RustLocalPolicyPreparationRequest struct {
	ProfileID    string                        `json:"profileId"`
	Revision     string                        `json:"revision"`
	SourceDigest string                        `json:"sourceDigest"`
	Websites     []PurposeRoute                `json:"websites"`
	Apps         []RustLocalPolicyAppCandidate `json:"apps"`
}
type RustLocalPolicyTarget struct {
	Type        string   `json:"type"`
	Members     []string `json:"members"`
	Fingerprint string   `json:"fingerprint"`
}
type RustLocalPolicyExpectedRule struct {
	Type    string `json:"type"`
	Payload string `json:"payload"`
	Proxy   string `json:"proxy"`
}

// Offline preparation result, NOT a receipt of runtime installation. YAML
// contains secrets and may only traverse the private same-process staging
// bridge. Digests are local CAS identities, not public diagnostic fields.
type RustLocalPolicyPreparation struct {
	OK            bool                             `json:"ok"`
	Error         string                           `json:"error,omitempty"`
	ProfileID     string                           `json:"profileId,omitempty"`
	Revision      string                           `json:"revision,omitempty"`
	SourceDigest  string                           `json:"sourceDigest,omitempty"`
	RuntimeDigest string                           `json:"runtimeDigest,omitempty"`
	Mode          string                           `json:"mode,omitempty"`
	YAML          string                           `json:"yaml,omitempty"`
	Expected      []RustLocalPolicyExpectedRule    `json:"expected"`
	Targets       map[string]RustLocalPolicyTarget `json:"targets"`
	WebsiteStatus []string                         `json:"websiteStatus"`
	AppStatus     []string                         `json:"appStatus"`
	AppliedApps   []RustLocalPolicyAppCandidate    `json:"appliedApps"` // included in prepared YAML, not yet running
}

func rustCandidateDigest(b []byte) string {
	sum := sha256.Sum256(b)
	return hex.EncodeToString(sum[:])
}

// Bound total membership before selector fingerprint construction; never
// expose a partial catalogue if limits are exceeded.
func rustCandidateTargets(top map[string]*yaml.Node) (map[string]RustLocalPolicyTarget, string) {
	gs := top["proxy-groups"]
	if gs != nil {
		if len(gs.Content) > maxRustPreparedGroups {
			return nil, "purpose_routes_too_large"
		}
		total := 0
		for _, g := range gs.Content {
			m, ok := rustPreviewFieldsMap(g, "name type proxies url interval tolerance lazy")
			if !ok || !rustPreviewIsSequence(m["proxies"]) {
				return nil, "groups"
			}
			n := len(m["proxies"].Content)
			if n > maxRustPreparedMembership-total {
				return nil, "purpose_routes_too_large"
			}
			total += n
		}
	}
	fps := rustLocalTargetFingerprints(top)
	result := make(map[string]RustLocalPolicyTarget, len(fps))
	add := func(n *yaml.Node, allow string) {
		m, ok := rustPreviewFieldsMap(n, allow)
		if !ok {
			return
		}
		name := rustPreviewScalarString(m["name"])
		fp, exists := fps[name]
		if !exists {
			return
		}
		members := make([]string, 0)
		if list := m["proxies"]; list != nil {
			for _, item := range list.Content {
				members = append(members, rustPreviewScalarString(item))
			}
		}
		result[name] = RustLocalPolicyTarget{Type: rustPreviewScalarString(m["type"]), Members: members, Fingerprint: fp}
	}
	for _, p := range top["proxies"].Content {
		add(p, "name type server port username password tls sni skip-cert-verify udp alpn idle-session-check-interval idle-session-timeout min-idle-session up down uuid servername network flow client-fingerprint reality-opts")
	}
	if gs != nil {
		for _, g := range gs.Content {
			add(g, "name type proxies url interval tolerance lazy")
		}
	}
	if len(result) != len(fps) {
		return nil, "format"
	}
	return result, ""
}

// Caller alone authenticates app identities (package/signer/UID/scope). Both
// duplicates are discarded, never first/last-wins. A stale child website policy
// intentionally blocks category inheritance instead of silently choosing a
// different proxy; ordinary authored rules and MATCH continue unchanged.
func PrepareRustLocalPolicyCandidate(data []byte, req RustLocalPolicyPreparationRequest) RustLocalPolicyPreparation {
	fail := func(code string) RustLocalPolicyPreparation { return RustLocalPolicyPreparation{Error: code} }
	if !profileIDPattern.MatchString(req.ProfileID) || !profileIDPattern.MatchString(req.Revision) || !fingerprintPattern.MatchString(req.SourceDigest) {
		return fail("purpose_routes_invalid_policy")
	}
	if len(data) == 0 {
		return fail("format")
	}
	if len(data) > rustProfileMax || len(req.Websites) > len(purposeOrder)+maxPurposeWebsites || len(req.Apps) > maxRustAppBindings {
		return fail("purpose_routes_too_large")
	}
	if rustCandidateDigest(data) != req.SourceDigest {
		return fail("purpose_routes_source_changed")
	}
	_, top, reason := rustCheckedLocalDocument(data)
	if reason != "" {
		return fail(reason)
	}
	if len(top["rules"].Content) > 16384 {
		return fail("purpose_routes_too_large")
	}
	targets, reason := rustCandidateTargets(top)
	if reason != "" {
		return fail(reason)
	}
	websiteStatus := make([]string, len(req.Websites))
	appStatus := make([]string, len(req.Apps))
	counts := make(map[string]int)
	customs := 0
	for _, r := range req.Websites {
		if len(r.Purpose) > len(websitePurposePrefix)+253 || len(r.Group) > 512 || len(r.Fingerprint) > 64 {
			return fail("purpose_routes_invalid_policy")
		}
		counts[r.Purpose]++
		if _, ok := customWebsiteHost(r.Purpose); ok {
			customs++
		}
	}
	if customs > maxPurposeWebsites {
		return fail("purpose_routes_too_large")
	}
	pkgCounts := make(map[string]int)
	uidCounts := make(map[int32]int)
	for _, r := range req.Apps {
		if len(r.PackageName) > 255 || len(r.Target) > 512 || len(r.Fingerprint) > 64 {
			return fail("purpose_routes_invalid_policy")
		}
		pkgCounts[strings.ToLower(r.PackageName)]++
		uidCounts[r.UID]++
	}
	validTarget := func(name, fp string) bool {
		t, ok := targets[name]
		return ok && fingerprintPattern.MatchString(fp) && t.Fingerprint == fp
	}
	validWebsites := make([]PurposeRoute, 0, len(req.Websites))
	blockedChildren := make(map[string]bool)
	for i, r := range req.Websites {
		_, custom := customWebsiteHost(r.Purpose)
		if counts[r.Purpose] != 1 || (!custom && len(purposeDomains[r.Purpose]) == 0) {
			websiteStatus[i] = "invalid"
		} else if !validTarget(r.Group, r.Fingerprint) {
			websiteStatus[i] = "needs_reselect"
		} else {
			websiteStatus[i] = "prepared"
			validWebsites = append(validWebsites, r)
		}
		if websiteStatus[i] != "prepared" {
			blockedChildren[r.Purpose] = true
		}
	}
	validApps := make([]rustVerifiedAppBinding, 0, len(req.Apps))
	appBindings := make([]RustLocalPolicyAppCandidate, 0, len(req.Apps))
	for i, r := range req.Apps {
		if !rustPackagePattern.MatchString(r.PackageName) || r.UID < 10000 || pkgCounts[strings.ToLower(r.PackageName)] != 1 || uidCounts[r.UID] != 1 {
			appStatus[i] = "identity_unverified"
		} else if !validTarget(r.Target, r.Fingerprint) {
			appStatus[i] = "needs_reselect"
		} else {
			appStatus[i] = "prepared"
			validApps = append(validApps, rustVerifiedAppBinding{Package: r.PackageName, UID: r.UID, Target: r.Target, Fingerprint: r.Fingerprint})
			appBindings = append(appBindings, r)
		}
	}
	prepared, reason := rustPrepareLocalPolicyFiltered(data, validWebsites, validApps, blockedChildren)
	if reason != "" {
		return fail(reason)
	}
	expected := make([]RustLocalPolicyExpectedRule, len(prepared.Expected))
	for i, r := range prepared.Expected {
		expected[i] = RustLocalPolicyExpectedRule{Type: r.Type, Payload: r.Payload, Proxy: r.Proxy}
	}
	mode := rustPreviewScalarString(top["mode"])
	if mode == "" {
		mode = "rule"
	}
	sort.Slice(appBindings, func(i, j int) bool { return appBindings[i].PackageName < appBindings[j].PackageName })
	return RustLocalPolicyPreparation{OK: true, ProfileID: req.ProfileID, Revision: req.Revision, SourceDigest: req.SourceDigest, RuntimeDigest: rustCandidateDigest(prepared.YAML), Mode: mode, YAML: string(prepared.YAML), Expected: expected, Targets: targets, WebsiteStatus: websiteStatus, AppStatus: appStatus, AppliedApps: appBindings}
}
