package config

import (
	"encoding/json"
	"errors"
	"fmt"
	"slices"

	"github.com/dlclark/regexp2"

	"cfa/native/common"

	"github.com/metacubex/mihomo/common/utils"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/log"
)

var processors = []processor{
	patchExternalController, // must before patchOverride, so we only apply ExternalController in Override settings
	patchOverride,
	patchGeneral,
	patchProfile,
	patchDns,
	patchTun,
	patchListeners,
	patchProviders,
	patchProxies,
	validateAnyTLSPorts,
	validateRealityOptions,
	patchAutomaticHintMembers,
	patchGroupHealth,
	validConfig,
}

type processor func(cfg *config.RawConfig, profileDir string) error

// Validate the entire override before touching subscription defaults: Go's decoder
// otherwise applies valid fields even when a later malformed field returns an error.
func applyOverride(cfg *config.RawConfig, content string) error {
	if !isObjectJSON(content) {
		return errors.New("malformed override")
	}
	var override config.RawConfig
	if err := json.Unmarshal([]byte(content), &override); err != nil {
		return errors.New("invalid override field")
	}
	if err := json.Unmarshal([]byte(content), cfg); err != nil {
		return err
	}
	// Profiles without an active DNS section use Android's built-in policy.
	// Carry only the explicit node override into that policy, never dormant
	// DNS servers from a disabled profile.
	if !cfg.DNS.Enable && len(override.DNS.ProxyServerNameserver) > 0 {
		useBuiltinDNS(cfg)
		cfg.DNS.ProxyServerNameserver = override.DNS.ProxyServerNameserver
	}
	return nil
}

func patchOverride(cfg *config.RawConfig, _ string) error {
	if err := applyOverride(cfg, ReadOverride(OverrideSlotPersist)); err != nil {
		log.Warnln("Ignored invalid persist override")
	}
	if err := applyOverride(cfg, ReadOverride(OverrideSlotSession)); err != nil {
		log.Warnln("Ignored invalid session override")
	}

	return nil
}

func patchExternalController(cfg *config.RawConfig, _ string) error {
	cfg.ExternalController = ""
	cfg.ExternalControllerTLS = ""

	return nil
}

func patchGeneral(cfg *config.RawConfig, profileDir string) error {
	cfg.Interface = ""
	cfg.RoutingMark = 0
	if cfg.ExternalController != "" || cfg.ExternalControllerTLS != "" {
		cfg.ExternalUI = profileDir + "/ui"
	}

	return nil
}

func patchProfile(cfg *config.RawConfig, _ string) error {
	cfg.Profile.StoreSelected = false
	cfg.Profile.StoreFakeIP = true

	return nil
}

func useBuiltinDNS(cfg *config.RawConfig) {
	cfg.DNS = config.DefaultRawConfig().DNS
	cfg.DNS.Enable = true
	cfg.DNS.NameServer = defaultNameServers
	cfg.DNS.EnhancedMode = C.DNSFakeIP
	cfg.DNS.FakeIPRange = defaultFakeIPRange
	cfg.DNS.FakeIPFilter = defaultFakeIPFilter
	cfg.ClashForAndroid.AppendSystemDNS = true
}

func patchDns(cfg *config.RawConfig, _ string) error {
	if !cfg.DNS.Enable {
		useBuiltinDNS(cfg)
	}

	// Add only our implicit entry; never sort, normalize, or deduplicate user resolvers.
	if cfg.ClashForAndroid.AppendSystemDNS && !slices.Contains(cfg.DNS.NameServer, "system://") {
		cfg.DNS.NameServer = append(cfg.DNS.NameServer, "system://")
	}

	return nil
}

// Mihomo shares each node's results by URL. Apply the same status check to
// manual tests on selectors and automatic checks on their member groups.
func patchGroupHealth(cfg *config.RawConfig, _ string) error {
	for _, group := range cfg.ProxyGroup {
		if _, explicit := group["expected-status"]; explicit || !canonicalConfigKeys(group) {
			continue
		}
		if group["use"] != nil || group["include-all"] != nil || group["include-all-providers"] != nil {
			continue // provider-managed tests may inherit a different URL
		}
		switch group["url"] {
		case "http://www.gstatic.com/generate_204":
			group["url"] = C.DefaultTestURL
		case nil, "", C.DefaultTestURL:
			// A static group without a URL uses Mihomo's HTTPS generate_204.
		default:
			continue
		}
		group["expected-status"] = "204"
	}
	return nil
}

func patchTun(cfg *config.RawConfig, _ string) error {
	cfg.Tun.Enable = false
	cfg.Tun.AutoRoute = false
	cfg.Tun.AutoDetectInterface = false
	return nil
}

func patchListeners(cfg *config.RawConfig, _ string) error {
	newListeners := make([]map[string]any, 0, len(cfg.Listeners))
	for _, mapping := range cfg.Listeners {
		if proxyType, existType := mapping["type"].(string); existType {
			switch proxyType {
			case "tproxy", "redir", "tun":
				continue // remove those listeners which is not supported
			}
		}
		newListeners = append(newListeners, mapping)
	}
	cfg.Listeners = newListeners
	return nil
}

func patchProviders(cfg *config.RawConfig, profileDir string) error {
	forEachProviders(cfg, func(index int, total int, key string, provider map[string]any, prefix string) {
		path, _ := provider["path"].(string)
		if len(path) > 0 {
			path = common.ResolveAsRoot(path)
		} else if url, ok := provider["url"].(string); ok {
			path = prefix + "/" + utils.MakeHash([]byte(url)).String() // same as C.GetPathByHash
		} else {
			return // both path and url are empty, maybe inline provider
		}
		provider["path"] = profileDir + "/providers/" + path
	})

	return nil
}

func validConfig(cfg *config.RawConfig, _ string) error {
	if len(cfg.Proxy) == 0 && len(cfg.ProxyProvider) == 0 {
		return errors.New("profile does not contain `proxies` or `proxy-providers`")
	}

	if _, err := regexp2.Compile(cfg.ClashForAndroid.UiSubtitlePattern, 0); err != nil {
		return fmt.Errorf("compile ui-subtitle-pattern: %s", err.Error())
	}

	return nil
}

func process(cfg *config.RawConfig, profileDir string) error {
	for _, p := range processors {
		if err := p(cfg, profileDir); err != nil {
			return err
		}
	}

	return nil
}
