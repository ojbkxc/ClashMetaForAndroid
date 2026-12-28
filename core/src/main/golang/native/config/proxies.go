package config

import (
	"strings"

	"github.com/metacubex/mihomo/config"
)

func getStringField(m map[string]any, key string) string {
	v, ok := m[key]
	if !ok {
		return ""
	}
	s, ok := v.(string)
	if !ok {
		return ""
	}
	return strings.TrimSpace(s)
}

func hasRealityPublicKey(proxy map[string]any) bool {
	raw, ok := proxy["reality-opts"]
	if !ok || raw == nil {
		return false
	}
	switch opts := raw.(type) {
	case map[string]any:
		return getStringField(opts, "public-key") != ""
	case map[any]any:
		v, exists := opts["public-key"]
		if !exists {
			return false
		}
		s, ok := v.(string)
		return ok && strings.TrimSpace(s) != ""
	default:
		return false
	}
}

// The pinned structure decoder first looks for an exact field, then accepts
// case-folded and underscore/hyphen equivalent keys. Inserting an exact key
// ahead of an authored alias would silently override what that decoder sees.
// Never pick an arbitrary value among multiple authored aliases here.
func hasCoreFieldAlias(proxy map[string]any, field string) bool {
	for key := range proxy {
		if key != field && strings.EqualFold(strings.ReplaceAll(key, "_", "-"), field) {
			return true
		}
	}
	return false
}

func fallbackStringField(proxy map[string]any, target string, aliases ...string) {
	// Only fill absent/blank string fields; malformed explicit values must
	// reach the core's validation instead of being silently overwritten.
	if raw, exists := proxy[target]; exists {
		value, valid := raw.(string)
		if !valid || strings.TrimSpace(value) != "" {
			return
		}
	} else if hasCoreFieldAlias(proxy, target) {
		return
	}
	for _, alias := range aliases {
		if val := getStringField(proxy, alias); val != "" {
			proxy[target] = val
			return
		}
	}
}

func patchProxies(cfg *config.RawConfig, _ string) error {
	globalFingerprint := strings.TrimSpace(cfg.GlobalClientFingerprint)

	for _, proxy := range cfg.Proxy {
		patchProxyMap(proxy, globalFingerprint)
	}
	for _, provider := range cfg.ProxyProvider {
		switch payload := provider["payload"].(type) {
		case []any:
			for _, item := range payload {
				if proxy, ok := item.(map[string]any); ok {
					patchProxyMap(proxy, globalFingerprint)
				}
			}
		case []map[string]any:
			for _, proxy := range payload {
				patchProxyMap(proxy, globalFingerprint)
			}
		}
	}

	return nil
}

func patchProxyMap(proxy map[string]any, globalFingerprint string) {
	if proxy == nil {
		return
	}

	// The pinned core adapter dispatch is case-sensitive. An alias-only
	// switch previously patched fields while still passing an invalid type.
	kind := strings.ToLower(getStringField(proxy, "type"))
	if kind == "hy2" {
		kind = "hysteria2" // Also recognized by the core subscription converter.
	}
	switch kind {
	case "vless", "hysteria2", "anytls", "tuic", "trojan", "hysteria", "vmess":
		proxy["type"] = kind
	}
	switch kind {
	case "vless":
		fallbackStringField(proxy, "servername", "server-name", "sni")

		if hasRealityPublicKey(proxy) {
			if _, exists := proxy["tls"]; !exists && !hasCoreFieldAlias(proxy, "tls") {
				proxy["tls"] = true
			}
			raw, exists := proxy["client-fingerprint"]
			fp, valid := raw.(string)
			if (!exists && !hasCoreFieldAlias(proxy, "client-fingerprint")) || (valid && strings.TrimSpace(fp) == "") {
				if globalFingerprint != "" {
					proxy["client-fingerprint"] = globalFingerprint
				} else {
					proxy["client-fingerprint"] = "chrome"
				}
			}
		}

	case "hysteria2":
		fallbackStringField(proxy, "sni", "servername", "server-name")

		if rawObfs, exists := proxy["obfs"]; exists {
			if obfsStr, ok := rawObfs.(string); ok {
				switch strings.ToLower(strings.TrimSpace(obfsStr)) {
				case "", "none", "plain":
					// Removing the exact key would expose an otherwise ignored
					// case alias to the decoder. Keep the disabled exact value
					// authoritative without deleting any authored alias.
					if hasCoreFieldAlias(proxy, "obfs") {
						proxy["obfs"] = ""
					} else {
						delete(proxy, "obfs")
					}
					delete(proxy, "obfs-password")
				case "salamander", "gecko":
					// Canonical protocol identifier only, never its password
					// or packet-size options.
					proxy["obfs"] = strings.ToLower(strings.TrimSpace(obfsStr))
				}
			}
		}

	case "anytls", "tuic", "trojan", "hysteria":
		fallbackStringField(proxy, "sni", "servername", "server-name")

	case "vmess":
		fallbackStringField(proxy, "servername", "server-name", "sni")
	}
}
