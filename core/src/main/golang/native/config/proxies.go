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

func fallbackStringField(proxy map[string]any, target string, aliases ...string) {
	if getStringField(proxy, target) != "" {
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
		payload, ok := provider["payload"].([]any)
		if !ok {
			continue
		}
		for _, item := range payload {
			if proxy, ok := item.(map[string]any); ok {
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

	switch strings.ToLower(getStringField(proxy, "type")) {
	case "vless":
		fallbackStringField(proxy, "servername", "server-name", "sni")

		if hasRealityPublicKey(proxy) {
			proxy["tls"] = true
			if getStringField(proxy, "client-fingerprint") == "" {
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
					delete(proxy, "obfs")
					delete(proxy, "obfs-password")
				}
			}
		}

	case "anytls", "tuic", "trojan", "hysteria":
		fallbackStringField(proxy, "sni", "servername", "server-name")

	case "vmess":
		fallbackStringField(proxy, "servername", "server-name", "sni")
	}
}
