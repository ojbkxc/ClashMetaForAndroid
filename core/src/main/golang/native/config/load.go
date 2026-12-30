package config

import (
	"errors"
	"os"
	P "path"
	"path/filepath"
	"sync"

	"cfa/native/app"
	"cfa/native/traffic"
	"cfa/native/tunnel"
	MProcess "github.com/metacubex/mihomo/component/process"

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

// parseLocked requires profileLoadLock; Mihomo temporarily mutates general
// process-wide settings while parsing and rolls them back on return.
func parseLocked(rawConfig *config.RawConfig) (*config.Config, error) {
	cfg, err := config.ParseRawConfig(rawConfig)
	if err != nil {
		return nil, err
	}

	return cfg, nil
}

// Serialize native configuration transactions, including temporary settings
// applied by the parser. Otherwise validation may roll back to its old
// snapshot after an unrelated Load has installed its new configuration.
// This does not serialize ordinary tunnel traffic or provider downloads.
var profileLoadLock sync.Mutex

func validateUnappliedConfig(rawConfig *config.RawConfig) error {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	cfg, err := parseLocked(rawConfig)
	if err != nil {
		return err
	}
	discardUnappliedConfig(cfg)
	return nil
}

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
		// This is a failed profile-install request, not a new history owner.
		// Retire only the private history capability; leave live routing/active rank intact.
		profileLoadLock.Lock()
		loadedRankingHistory.clearLocked()
		profileLoadLock.Unlock()
		return err
	}
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	return loadProfile(path, policy)
}

func loadProfile(path string, policy PurposeRoutePolicy) error {
	loadedRankingHistory.clearLocked()
	homeEpoch := loadedHomeCatalogue.beginLocked()
	defer loadedHomeCatalogue.finishLocked(homeEpoch)
	rawCfg, err := UnmarshalAndPatch(path)
	if err != nil {
		// YAML and adapter errors can quote entire input values. Do not send
		// these or the profile path to logcat, notifications or JNI callers.
		var fileErr *os.PathError
		if errors.As(err, &fileErr) {
			log.Errorln("Cannot read local profile")
			return errDownloadStorage
		}
		log.Errorln("Invalid profile configuration")
		return errDownloadInvalid
	}

	cfg, err := parseLocked(rawCfg)
	if err != nil {
		log.Errorln("Profile rejected by the core")
		return errDownloadInvalid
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
	appRules, appReceipt := buildAppPurposeOverlay(cfg, policy, fingerprints)
	cfg.Rules = appRules

	// Install guards before any provider checks or application dials can
	// observe these adapters. Validation-only parses never register clients.
	clients := prepareMobileTransports(rawCfg.Proxy, cfg.Proxies)
	installMobileProfile(&mobileProfile{clients: clients, health: prepareMobileHealth(rawCfg, cfg)})
	// Cancel old endpoint measurements before swapping the live adapter instances.
	tunnel.ConfigureNodeMeasurements(rawCfg.Proxy, cfg.Proxies, cfg.Providers, rawCfg.ProxyProvider)
	// like hub.Parse()
	loadedHomeCatalogue.beforeApplyLocked(homeEpoch, cfg)
	rankingSerial := traffic.BeginRanking(cfg.General != nil && cfg.General.FindProcessMode != MProcess.FindProcessOff)
	hub.ApplyConfig(cfg)

	app.ApplySubtitlePattern(rawCfg.ClashForAndroid.UiSubtitlePattern)
	publishPurposeReceipt(policy, fingerprints, cfg, appReceipt)
	if !purposeOverlayInstalled(cfg, policy) {
		traffic.EndRanking()
		publishNodeShares("", nil, nil)
		return errPurposeReselect
	}
	publishNodeShares(path, rawCfg, cfg)
	loadedHomeCatalogue.publishLocked(homeEpoch, filepath.Base(filepath.Clean(path)), cfg)
	loadedRankingHistory.publishLocked(filepath.Base(filepath.Clean(path)), rankingSerial)

	return nil
}

func LoadDefault() {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	loadedRankingHistory.clearLocked()
	homeEpoch := loadedHomeCatalogue.beginLocked()
	defer loadedHomeCatalogue.finishLocked(homeEpoch)
	cfg, err := config.Parse([]byte{})
	if err != nil {
		panic(err.Error())
	}

	traffic.EndRanking()
	installMobileProfile(nil)
	tunnel.ConfigureNodeMeasurements(nil, nil, nil, nil)
	loadedHomeCatalogue.beforeApplyLocked(homeEpoch, cfg)
	hub.ApplyConfig(cfg)
	publishPurposeReceipt(PurposeRoutePolicy{Routes: []PurposeRoute{}}, nil, nil)
	publishNodeShares("", nil, nil)
}
