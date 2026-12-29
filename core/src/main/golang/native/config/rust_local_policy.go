package config

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"regexp"
	"sort"
	"strings"
	"unicode"
	"unicode/utf8"

	"go.yaml.in/yaml/v3"
)

// These bindings are internal and may only come from a freshly verified
// Android identity, never from a raw imported subscription or UI request.
// No call site is installed until Android owner guard + native receipt work.
type rustVerifiedAppBinding struct {
	Package     string
	UID         int32
	Target      string
	Fingerprint string
}

type rustExpectedRule struct{ Type, Payload, Proxy string }
type rustPreparedLocalPolicy struct {
	YAML     []byte             // contains node credentials; never log or return to UI
	Expected []rustExpectedRule // complete expected native rule sequence
}

var rustPackagePattern = regexp.MustCompile(`^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$`)

const maxRustAppBindings = 64

func rustLocalTargetName(s string) bool {
	return s != "" && len(s) <= 512 && s == strings.TrimSpace(s) && !strings.ContainsAny(s, ",()") && strings.IndexFunc(s, unicode.IsControl) < 0
}

// Canonical typed representation: mapping key order and YAML style do not
// alter identity; sequence order, scalar tag/value and all credentials do.
func rustFingerprintTree(n *yaml.Node) (any, bool) {
	if n == nil {
		return nil, false
	}
	switch n.Kind {
	case yaml.ScalarNode:
		return []string{n.ShortTag(), n.Value}, true
	case yaml.SequenceNode:
		out := make([]any, 0, len(n.Content))
		for _, v := range n.Content {
			x, ok := rustFingerprintTree(v)
			if !ok {
				return nil, false
			}
			out = append(out, x)
		}
		return out, true
	case yaml.MappingNode:
		if len(n.Content)%2 != 0 {
			return nil, false
		}
		out := make(map[string]any, len(n.Content)/2)
		for i := 0; i < len(n.Content); i += 2 {
			k := n.Content[i]
			if k.Kind != yaml.ScalarNode || k.ShortTag() != "!!str" {
				return nil, false
			}
			if _, exists := out[k.Value]; exists {
				return nil, false
			}
			x, ok := rustFingerprintTree(n.Content[i+1])
			if !ok {
				return nil, false
			}
			out[k.Value] = x
		}
		return out, true
	}
	return nil, false
}

func rustLocalFingerprint(kind string, n *yaml.Node, members []string) string {
	tree, ok := rustFingerprintTree(n)
	if !ok {
		return ""
	}
	wire, err := json.Marshal([]any{"rust-local-target-v1", kind, tree, members})
	if err != nil {
		return ""
	}
	digest := sha256.Sum256(wire)
	return hex.EncodeToString(digest[:])
}

func rustCheckedLocalDocument(data []byte) (*yaml.Node, map[string]*yaml.Node, string) {
	if len(data) == 0 || len(data) > rustProfileMax || !utf8.Valid(data) {
		return nil, nil, "format"
	}
	if reason := rustProfileFields(data); reason != "" {
		return nil, nil, reason
	}
	var doc yaml.Node
	if yaml.Unmarshal(data, &doc) != nil {
		return nil, nil, "format"
	}
	top, ok := rustPreviewFieldsMap(doc.Content[0], "mode log-level proxies proxy-groups rules")
	if !ok {
		return nil, nil, "format"
	}
	return &doc, top, ""
}

// Only named actual leaves and flat manual selectors of actual leaves.
// Never permit DIRECT/REJECT/GLOBAL, nested or dynamic automatic groups.
func rustLocalTargetFingerprints(top map[string]*yaml.Node) map[string]string {
	leaves := map[string]string{}
	for _, p := range top["proxies"].Content {
		m, ok := rustPreviewFieldsMap(p, "name type server port username password tls sni skip-cert-verify udp alpn idle-session-check-interval idle-session-timeout min-idle-session up down uuid servername network flow client-fingerprint reality-opts")
		if !ok {
			continue
		}
		name := rustPreviewScalarString(m["name"])
		if rustLocalTargetName(name) {
			if hash := rustLocalFingerprint("leaf", p, nil); hash != "" {
				leaves[name] = hash
			}
		}
	}
	out := map[string]string{}
	for k, v := range leaves {
		out[k] = v
	}
	if gs := top["proxy-groups"]; gs != nil {
		for _, g := range gs.Content {
			m, ok := rustPreviewFieldsMap(g, "name type proxies url interval tolerance lazy")
			if !ok || rustPreviewScalarString(m["type"]) != "select" {
				continue
			}
			name := rustPreviewScalarString(m["name"])
			if !rustLocalTargetName(name) {
				continue
			}
			list := m["proxies"]
			if !rustPreviewIsSequence(list) || len(list.Content) == 0 {
				continue
			}
			memberHashes := []string{}
			seen := map[string]bool{}
			valid := true
			for _, item := range list.Content {
				member := rustPreviewScalarString(item)
				fp := leaves[member]
				if fp == "" || seen[member] {
					valid = false
					break
				}
				seen[member] = true
				memberHashes = append(memberHashes, fp)
			}
			if valid {
				if hash := rustLocalFingerprint("selector", g, memberHashes); hash != "" {
					out[name] = hash
				}
			}
		}
	}
	return out
}

func rustExpectedAuthoredRule(raw string) rustExpectedRule {
	parts := strings.Split(raw, ",")
	for i := range parts {
		parts[i] = strings.TrimSpace(parts[i])
	}
	if parts[0] == "MATCH" {
		return rustExpectedRule{"Match", "", parts[1]}
	}
	ty := map[string]string{"DOMAIN": "Domain", "DOMAIN-SUFFIX": "DomainSuffix", "DOMAIN-KEYWORD": "DomainKeyword"}[parts[0]]
	// The preview grammar already validated the three parts. Native lowercases
	// DOMAIN using Unicode, the other two ASCII only; reject non-ASCII below.
	return rustExpectedRule{ty, strings.ToLower(parts[1]), parts[2]}
}

// Builds but does NOT install. Caller must gate on verified native capability,
// check nativeValidateConfig, and read back the exact sequence from an
// authenticated live /rules AFTER successful attach. Keep original untouched.
func rustPrepareLocalPolicy(data []byte, websites []PurposeRoute, apps []rustVerifiedAppBinding) (rustPreparedLocalPolicy, string) {
	return rustPrepareLocalPolicyFiltered(data, websites, apps, nil)
}

func rustPrepareLocalPolicyFiltered(data []byte, websites []PurposeRoute, apps []rustVerifiedAppBinding, blockedChildren map[string]bool) (rustPreparedLocalPolicy, string) {
	var empty rustPreparedLocalPolicy
	doc, top, reason := rustCheckedLocalDocument(data)
	if reason != "" {
		return empty, reason
	}
	if len(apps) > maxRustAppBindings {
		return empty, "purpose_routes_invalid_policy"
	}
	custom, err := validatePurposeIDs(websites)
	if err != nil {
		return empty, "purpose_routes_invalid_policy"
	}
	fps := rustLocalTargetFingerprints(top)
	validTarget := func(group, fp string) bool { return fp != "" && fps[group] == fp }
	targets := map[string]string{}
	for _, r := range websites {
		if !validTarget(r.Group, r.Fingerprint) {
			return empty, "purpose_routes_needs_reselect"
		}
		targets[r.Purpose] = r.Group
	}
	seq := top["rules"]
	if len(seq.Content) > 16384 {
		return empty, "purpose_routes_too_large"
	}
	prepared := rustPreparedLocalPolicy{}
	merged := append([]*yaml.Node{}, seq.Content[:len(seq.Content)-1]...)
	for _, rule := range merged {
		raw := rustPreviewScalarString(rule)
		parts := strings.Split(raw, ",")
		if len(parts) == 3 && strings.IndexFunc(parts[1], func(r rune) bool { return r > 127 }) >= 0 {
			return empty, "purpose_routes_unsupported"
		}
		prepared.Expected = append(prepared.Expected, rustExpectedAuthoredRule(raw))
	}
	add := func(raw string, want rustExpectedRule) {
		merged = append(merged, &yaml.Node{Kind: yaml.ScalarNode, Tag: "!!str", Value: raw})
		prepared.Expected = append(prepared.Expected, want)
	}
	addDomain := func(host, target string, suffix bool) {
		if suffix {
			add("DOMAIN-SUFFIX,"+host+","+target, rustExpectedRule{"DomainSuffix", host, target})
		} else {
			add("DOMAIN,"+host+","+target, rustExpectedRule{"Domain", host, target})
		}
	}
	for _, id := range custom {
		host, _ := customWebsiteHost(id)
		addDomain(host, targets[id], false)
	}
	for parent, children := range purposeChildren {
		if target, ok := targets[parent]; ok {
			for _, child := range children {
				if _, explicit := targets[child]; !explicit && !blockedChildren[child] {
					targets[child] = target
				}
			}
		}
	}
	for _, id := range purposeOrder {
		if _, category := purposeChildren[id]; category {
			continue
		}
		if target, ok := targets[id]; ok {
			for _, domain := range purposeDomains[id] {
				addDomain(domain.host, target, domain.suffix)
			}
		}
	}
	sorted := append([]rustVerifiedAppBinding(nil), apps...)
	sort.Slice(sorted, func(i, j int) bool { return sorted[i].Package < sorted[j].Package })
	seenPackages := map[string]bool{}
	seenUIDs := map[int32]bool{}
	for _, app := range sorted {
		folded := strings.ToLower(app.Package)
		if len(app.Package) > 255 || !rustPackagePattern.MatchString(app.Package) || app.UID < 10000 || seenPackages[folded] || seenUIDs[app.UID] {
			return empty, "purpose_routes_identity_unverified"
		}
		if !validTarget(app.Target, app.Fingerprint) {
			return empty, "purpose_routes_needs_reselect"
		}
		seenPackages[folded] = true
		seenUIDs[app.UID] = true
		add(fmt.Sprintf("AND,((UID,%d),(PROCESS-NAME,%s)),%s", app.UID, app.Package, app.Target), rustExpectedRule{"AND", fmt.Sprintf("((Uid,%d) && (ProcessName,%s))", app.UID, app.Package), app.Target})
	}
	last := seq.Content[len(seq.Content)-1]
	merged = append(merged, last)
	prepared.Expected = append(prepared.Expected, rustExpectedAuthoredRule(rustPreviewScalarString(last)))
	if len(merged) > 16384 {
		return empty, "purpose_routes_too_large"
	}
	seq.Content = merged
	// Strict/private runtime fields identical to RustProfileCheck. No external
	// PROCESS/AND admission changes; this path alone generates trusted rules.
	mapping := doc.Content[0]
	for _, item := range []struct {
		key   string
		value any
	}{{"strict", true}, {"logbook", map[string]bool{"enable": false}}, {"traffic-ledger", map[string]bool{"enable": false}}, {"connection-notes", false}} {
		k, v := new(yaml.Node), new(yaml.Node)
		if k.Encode(item.key) != nil || v.Encode(item.value) != nil {
			return empty, "format"
		}
		mapping.Content = append(mapping.Content, k, v)
	}
	candidate, marshalErr := yaml.Marshal(doc)
	if marshalErr != nil || len(candidate) > rustProfileMax {
		return empty, "format"
	}
	prepared.YAML = candidate
	return prepared, ""
}
