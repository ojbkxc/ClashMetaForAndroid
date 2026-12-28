package config

import (
	"regexp"
	"strings"

	"github.com/metacubex/mihomo/config"
	"github.com/metacubex/mihomo/log"
)

// Keep in sync with RouteNodePresentation. Match exact information-shaped
// labels rather than substring keywords that could name a real node.
var subscriptionHintLabel = regexp.MustCompile(`(?i)^((剩[余餘]流量|[剩餘余]用流量|remaining (traffic|data))\s*[:：]\s*\d+([.,]\d+)?\s*([KMGTPE]i?B|B)|(距离下次重置剩[余餘]|距離下次重置剩[余餘]|下次重置|days until reset)\s*[:：]\s*\d+\s*(天|日|days?)|(套餐到期|订阅到期|訂閱到期|subscription expires|expires on)\s*[:：]\s*\d{4}[-/]\d{1,2}[-/]\d{1,2})$`)

func stringMembers(v any) ([]string, bool) {
	switch values := v.(type) {
	case []string:
		return values, true
	case []any:
		result := make([]string, 0, len(values))
		for _, value := range values {
			member, ok := value.(string)
			if !ok {
				return nil, false // preserve malformed input for core validation
			}
			result = append(result, member)
		}
		return result, true
	default:
		return nil, false
	}
}

// Exclude information-only static rows from explicit automatic groups,
// provided a concrete non-hint static proxy remains. Keep the node itself,
// manual selectors, rule targets, group order, and subscription file unchanged.
// Do not rewrite provider/dynamic groups: their final membership is not known.
func patchAutomaticHintMembers(cfg *config.RawConfig, _ string) error {
	hints := make(map[string]bool)
	ordinary := make(map[string]bool)
	seen := make(map[string]bool)
	for _, row := range cfg.Proxy {
		name, ok := row["name"].(string)
		if !ok || name == "" {
			continue
		}
		if seen[name] {
			return nil // ambiguous duplicate names must reach the existing parser
		}
		seen[name] = true
		kind, ok := row["type"].(string)
		if !ok || strings.TrimSpace(kind) == "" {
			continue
		}
		if subscriptionHintLabel.MatchString(strings.TrimSpace(name)) {
			hints[name] = true
			continue
		}
		switch strings.ToLower(strings.TrimSpace(kind)) {
		case "direct", "reject", "reject-drop", "pass", "compatibility":
			continue
		}
		ordinary[name] = true
	}
	if len(hints) == 0 {
		return nil
	}

	removed := 0
	for _, group := range cfg.ProxyGroup {
		kind, _ := group["type"].(string)
		if kind != "url-test" && kind != "fallback" {
			continue
		}
		if use, exists := group["use"]; exists {
			providers, valid := stringMembers(use)
			if !valid || len(providers) != 0 {
				continue
			}
		}
		dynamic := false
		for _, key := range []string{"include-all", "include-all-proxies", "include-all-providers"} {
			if value, exists := group[key]; exists {
				enabled, valid := value.(bool)
				if !valid || enabled {
					dynamic = true
					break
				}
			}
		}
		// Authored filters may remove otherwise ordinary candidates after
		// parsing. Do not risk changing the group's effective empty fallback.
		for _, key := range []string{"filter", "exclude-filter", "exclude-type"} {
			if value, exists := group[key]; exists {
				text, valid := value.(string)
				if !valid || strings.TrimSpace(text) != "" {
					dynamic = true
					break
				}
			}
		}
		if dynamic {
			continue
		}
		members, ok := stringMembers(group["proxies"])
		if !ok {
			continue
		}
		hasReal := false
		for _, member := range members {
			if ordinary[member] {
				hasReal = true
				break
			}
		}
		if !hasReal {
			continue
		}
		kept := make([]string, 0, len(members))
		for _, member := range members {
			if hints[member] {
				removed++
				continue
			}
			kept = append(kept, member)
		}
		if len(kept) == len(members) {
			continue
		}
		// Preserve original decoded representation for downstream parser/tests.
		switch group["proxies"].(type) {
		case []any:
			values := make([]any, len(kept))
			for i, name := range kept {
				values[i] = name
			}
			group["proxies"] = values
		default:
			group["proxies"] = kept
		}
	}
	if removed > 0 {
		log.Infoln("[APP] Excluded %d subscription-information members from automatic groups", removed)
	}
	return nil
}
