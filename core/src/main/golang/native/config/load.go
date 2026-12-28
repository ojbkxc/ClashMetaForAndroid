package config

import (
	"os"
	P "path"
	"path/filepath"
	"sync"

	"cfa/native/app"
	"cfa/native/tunnel"

	"github.com/metacubex/mihomo/config"
	"github.com/metacubex/mihomo/hub"
	"github.com/metacubex/mihomo/log"
)

func UnmarshalAndPatch(profilePath string) (*config.RawConfig, error) {
	configPath := P.Join(profilePath, "config.yaml")

	configData, err := os.ReadFile(configPath)
	if err != nil {
		return nil, err
	}

	rawConfig, err := config.UnmarshalRawConfig(configData)
	if err != nil {
		return nil, err
	}

	if err := process(rawConfig, profilePath); err != nil {
		return nil, err
	}

	return rawConfig, nil
}

func Parse(rawConfig *config.RawConfig) (*config.Config, error) {
	cfg, err := config.ParseRawConfig(rawConfig)
	if err != nil {
		return nil, err
	}

	return cfg, nil
}

var profileLoadLock sync.Mutex

// Existing callers, including validation and default service startup, retain
// the exact previous behavior: they do not supply a purpose policy.
func Load(path string) error {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	return loadProfile(path, PurposeRoutePolicy{ProfileID: filepath.Base(filepath.Clean(path)), Routes: []PurposeRoute{}})
}

func LoadWithPurposeRoutes(path, policyJSON string) error {
	policy, err := decodePurposePolicy(path, policyJSON)
	if err != nil {
		return err
	}
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	return loadProfile(path, policy)
}

func loadProfile(path string, policy PurposeRoutePolicy) error {
	rawCfg, err := UnmarshalAndPatch(path)
	if err != nil {
		log.Errorln("Load %s: %s", path, err.Error())

		return err
	}

	cfg, err := Parse(rawCfg)
	if err != nil {
		log.Errorln("Load %s: %s", path, err.Error())

		return err
	}

	// Compile only the exact local policy with the freshly parsed profile. A
	// missing/unsupported selector rejects this attempt before changing any
	// live routing, instead of silently using the default DIRECT route.
	fingerprints := purposeGroupFingerprints(rawCfg, cfg)
	rules, err := buildPurposeOverlay(cfg, policy, fingerprints)
	if err != nil {
		// The freshly parsed adapters have not been handed to the live tunnel.
		// Stop unused protocol clients without affecting the installed config.
		discardUnappliedConfig(cfg)
		return err
	}
	cfg.Rules = rules

	// Cancel old endpoint measurements before swapping the live adapter instances.
	tunnel.ConfigureNodeMeasurements(rawCfg.Proxy, cfg.Proxies, cfg.Providers, rawCfg.ProxyProvider)
	// like hub.Parse()
	hub.ApplyConfig(cfg)

	app.ApplySubtitlePattern(rawCfg.ClashForAndroid.UiSubtitlePattern)
	publishPurposeReceipt(policy, fingerprints, cfg)
	if !purposeOverlayInstalled(cfg, policy) {
		publishNodeShares("", nil, nil)
		return errPurposeReselect
	}
	publishNodeShares(path, rawCfg, cfg)

	return nil
}

func LoadDefault() {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	cfg, err := config.Parse([]byte{})
	if err != nil {
		panic(err.Error())
	}

	tunnel.ConfigureNodeMeasurements(nil, nil, nil, nil)
	hub.ApplyConfig(cfg)
	publishPurposeReceipt(PurposeRoutePolicy{Routes: []PurposeRoute{}}, nil, nil)
	publishNodeShares("", nil, nil)
}
