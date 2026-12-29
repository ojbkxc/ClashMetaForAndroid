package config

import (
	"bytes"
	"encoding/json"
	"io"
	"strings"

	"cfa/native/app"
	MProcess "github.com/metacubex/mihomo/component/process"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	RW "github.com/metacubex/mihomo/rules/wrapper"
	MT "github.com/metacubex/mihomo/tunnel"
)

const maxAppPurposeRoutes = 128

// Runtime bindings have already been authenticated by Android. The persisted
// signer identity is deliberately not exposed across JNI. A callback
// generation (profile + revision) still gates every actual match.
type AppPurposeRoute struct {
	PackageName string `json:"packageName"`
	UID         int    `json:"uid"`
	Group       string `json:"group"`
	Fingerprint string `json:"fingerprint"`
}

type AppPurposePolicy struct {
	Revision string            `json:"revision"`
	Routes   []AppPurposeRoute `json:"routes"`
}

type AppPurposeRouteReceipt struct {
	AppPurposeRoute
	Status string `json:"status"`
}

type AppPurposeReceipt struct {
	CanEdit  bool                     `json:"canEdit"`
	Revision string                   `json:"revision"`
	Routes   []AppPurposeRouteReceipt `json:"routes"`
}

// The runtime envelope is independent from the legacy website overlay.
// Structural corruption/oversize suppresses only app rules; the service
// regards absent/invalid receipts as unavailable, never as success.
func decodeAppPurposePolicy(raw json.RawMessage) *AppPurposePolicy {
	if len(raw) == 0 || len(raw) > 192*1024 {
		return nil
	}
	var p AppPurposePolicy
	d := json.NewDecoder(bytes.NewReader(raw))
	d.DisallowUnknownFields()
	if d.Decode(&p) != nil || !revisionPattern.MatchString(p.Revision) || p.Routes == nil || len(p.Routes) > maxAppPurposeRoutes {
		return nil
	}
	var rest any
	if d.Decode(&rest) != io.EOF {
		return nil
	}
	// Preserve bounded entries for per-rule receipts without echoing an
	// oversized/untrusted string into the joint IPC receipt.
	for _, route := range p.Routes {
		if len(route.PackageName) > 255 || len(route.Group) > 512 || len(route.Fingerprint) > 64 ||
			strings.ContainsAny(route.Group, "\x00\r\n") {
			return nil
		}
	}
	return &p
}

type appPurposeMatcher struct {
	profileID      string
	revision       string
	targets        map[int]string
	ownerLookup    func(*C.Metadata, string, string) int
	processEnabled func() bool
}

// The combined dispatch rule performs one independent, verified Android
// owner lookup per relevant connection, regardless of the number of bindings.
// Do not populate metadata.Uid (it would alter subscription-authored UID
// rules), use PROCESS-NAME/sharedUserId strings, or match internal traffic.
func (r *appPurposeMatcher) Match(m *C.Metadata, _ C.RuleMatchHelper) (bool, string) {
	if m == nil || m.Type != C.TUN || m.NetWork != C.TCP && m.NetWork != C.UDP ||
		m.RawSrcAddr == nil || m.RawDstAddr == nil || !r.processEnabled() {
		return false, ""
	}
	uid := r.ownerLookup(m, r.profileID, r.revision)
	target, ok := r.targets[uid]
	if !ok || uid <= 0 {
		return false, ""
	}
	return true, target
}
func (r *appPurposeMatcher) RuleType() C.RuleType { return C.Uid }

// The adapter is chosen per authenticated owner; do not fabricate a static
// adapter or expose individual application names in normal rule logs.
func (r *appPurposeMatcher) Adapter() string         { return "" }
func (r *appPurposeMatcher) Payload() string         { return "local-app" }
func (r *appPurposeMatcher) ProviderNames() []string { return nil }

var _ C.Rule = (*appPurposeMatcher)(nil)

func validAppPurposePackage(s string) bool {
	if len(s) == 0 || len(s) > 255 || !strings.Contains(s, ".") {
		return false
	}
	for _, part := range strings.Split(s, ".") {
		if len(part) == 0 {
			return false
		}
		for i := 0; i < len(part); i++ {
			c := part[i]
			if !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || i > 0 && (c >= '0' && c <= '9' || c == '_')) {
				return false
			}
		}
	}
	return true
}

// Called AFTER buildPurposeOverlay. Only a valid static target and unique
// authenticated owner may install a binding. A bad binding must not destroy
// the rest of the VPN or any existing website rules.
func buildAppPurposeOverlay(cfg *config.Config, policy PurposeRoutePolicy, fingerprints map[string]string) ([]C.Rule, *AppPurposeReceipt) {
	ap := policy.AppPolicy
	if ap == nil {
		return cfg.Rules, nil
	}
	receipt := &AppPurposeReceipt{Revision: ap.Revision, Routes: make([]AppPurposeRouteReceipt, 0, len(ap.Routes))}
	if len(ap.Routes) > maxAppPurposeRoutes {
		return cfg.Rules, receipt
	}
	uidCounts := make(map[int]int)
	pkgCounts := make(map[string]int)
	for _, route := range ap.Routes {
		uidCounts[route.UID]++
		pkgCounts[route.PackageName]++
	}
	allowed := app.PlatformVersion() >= 29 && profileIDPattern.MatchString(policy.ProfileID) && revisionPattern.MatchString(ap.Revision) &&
		cfg.General != nil && cfg.General.FindProcessMode != MProcess.FindProcessOff && purposeControllerCompatible(cfg)
	matcher := &appPurposeMatcher{profileID: policy.ProfileID, revision: ap.Revision, targets: make(map[int]string),
		processEnabled: func() bool { return MT.FindProcessMode() != MProcess.FindProcessOff },
		ownerLookup: func(meta *C.Metadata, profileID, revision string) int {
			return app.QueryVerifiedAppOwnerUid(meta.RawSrcAddr, meta.RawDstAddr, profileID, revision)
		},
	}
	validated := map[string]bool{}
	for _, route := range ap.Routes {
		item := AppPurposeRouteReceipt{AppPurposeRoute: route, Status: "invalid"}
		if allowed && validAppPurposePackage(route.PackageName) && route.UID > 0 && route.UID <= 2147483647 &&
			uidCounts[route.UID] == 1 && pkgCounts[route.PackageName] == 1 &&
			fingerprintPattern.MatchString(route.Fingerprint) && fingerprints[route.Group] == route.Fingerprint {
			targetOK, checked := validated[route.Group]
			if !checked {
				targetOK = eligiblePurposeGroup(cfg, route.Group) || purposeLeaf(cfg, route.Group)
				validated[route.Group] = targetOK
			}
			if targetOK {
				matcher.targets[route.UID] = route.Group
				item.Status = "applied"
			}
		}
		receipt.Routes = append(receipt.Routes, item)
	}
	if len(matcher.targets) == 0 {
		return cfg.Rules, receipt
	}
	firstMatch := len(cfg.Rules)
	for i, rule := range cfg.Rules {
		if rule.RuleType() == C.MATCH {
			firstMatch = i
			break
		}
	}
	rules := make([]C.Rule, 0, len(cfg.Rules)+1)
	rules = append(rules, cfg.Rules[:firstMatch]...)
	rules = append(rules, RW.NewRuleWrapper(matcher))
	rules = append(rules, cfg.Rules[firstMatch:]...)
	return rules, receipt
}

// Re-evaluate the installed native rule objects and target adapter identities.
// The Android caller independently revalidates signer and owner-guard state;
// applied means matcher installed, not that an app's traffic has traversed it.
func verifiedAppPurposeReceipt(cfg *config.Config, receipt *AppPurposeReceipt, fingerprints map[string]string) *AppPurposeReceipt {
	if receipt == nil {
		return nil
	}
	out := &AppPurposeReceipt{Revision: receipt.Revision, Routes: append([]AppPurposeRouteReceipt{}, receipt.Routes...)}
	actual := MT.Rules()
	same := cfg != nil && len(cfg.Rules) == len(actual)
	var installed *appPurposeMatcher
	if same {
		for i, rule := range actual {
			if rule != cfg.Rules[i] {
				same = false
				break
			}
			w, ok := rule.(C.RuleWrapper)
			if !ok {
				continue
			}
			if candidate, ok := w.Unwrap().(*appPurposeMatcher); ok && !w.IsDisabled() {
				installed = candidate
			}
		}
	}
	proxies := MT.Proxies()
	checkedTargets := map[string]bool{}
	targetAvailable := func(group string) bool {
		targetOK, checked := checkedTargets[group]
		if !checked {
			targetOK = cfg != nil && proxies[group] == cfg.Proxies[group] &&
				(eligiblePurposeGroup(cfg, group) || purposeLeaf(cfg, group))
			checkedTargets[group] = targetOK
		}
		return targetOK
	}
	// An empty list may still accept a new binding. Only an actual live
	// rule-mode Android owner callback and an eligible verified target authorize editing.
	if same && MT.Mode() == MT.Rule && MT.FindProcessMode() != MProcess.FindProcessOff &&
		app.VerifiedAppOwnerAvailable() {
		for name, fingerprint := range fingerprints {
			if fingerprintPattern.MatchString(fingerprint) && targetAvailable(name) {
				out.CanEdit = true
				break
			}
		}
	}
	for i := range out.Routes {
		route := &out.Routes[i]
		if route.Status != "applied" {
			continue
		}
		if !same || installed == nil || installed.revision != receipt.Revision ||
			installed.targets[route.UID] != route.Group || !targetAvailable(route.Group) ||
			MT.FindProcessMode() == MProcess.FindProcessOff {
			route.Status = "invalid"
		} else if MT.Mode() != MT.Rule {
			route.Status = "inactive"
		}
	}
	return out
}
