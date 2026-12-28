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
	if err := json.Unmarshal([]byte(content), new(config.RawConfig)); err != nil {
		return errors.New("invalid override field")
	}
	return json.Unmarshal([]byte(content), cfg)
}

func patchOverride(cfg *config.RawConfig, _ string) error {
	applyOverrides(cfg, ReadOverride(OverrideSlotPersist), ReadOverride(OverrideSlotSession))
	return nil
}

// Detect a supplied node-resolver override separately from its value.
// A null override explicitly follows the profile; an empty array stays empty.
func setsNodeDNS(content string) bool {
	var fields struct {
		DNS struct {
			ProxyServerNameserver json.RawMessage `json:"proxy-server-nameserver"`
		} `json:"dns"`
	}
	return json.Unmarshal([]byte(content), &fields) == nil && fields.DNS.ProxyServerNameserver != nil
}

func applyOverrides(cfg *config.RawConfig, persist, session string) {
	profileNodes := cfg.DNS.ProxyServerNameserver
	// Do not let decoding an override array mutate the saved profile slice.
	cfg.DNS.ProxyServerNameserver = nil
	explicit := false
	if err := applyOverride(cfg, persist); err != nil {
		log.Warnln("Ignored invalid persist override")
	} else if setsNodeDNS(persist) {
		explicit = true
	}
	if err := applyOverride(cfg, session); err != nil {
		log.Warnln("Ignored invalid session override")
	} else if setsNodeDNS(session) {
		explicit = true
	}
	if !explicit {
		// Automatic mode respects authored DNS, including explicitly empty
		// lists. Only supply a default for an absent active profile list.
		if cfg.DNS.Enable && profileNodes != nil {
			cfg.DNS.ProxyServerNameserver = profileNodes
		} else {
			cfg.DNS.ProxyServerNameserver = []string{"https://doh.pub/dns-query", "tls://223.5.5.5:853"}
		}
	} else if cfg.DNS.Enable && cfg.DNS.ProxyServerNameserver == nil {
		cfg.DNS.ProxyServerNameserver = profileNodes
	}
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
		// Only the app's node choice survives a disabled DNS section.
		nodes := cfg.DNS.ProxyServerNameserver
		useBuiltinDNS(cfg)
		cfg.DNS.ProxyServerNameserver = nodes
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
