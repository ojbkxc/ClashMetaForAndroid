package config

import (
	"cfa/native/tunnel"
	MC "github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
)

// Home catalogue identity only. Every access is under profileLoadLock.
// No reader is exported until the native/service contract is verified.
type homeCatalogueOwner struct {
	catalogue             tunnel.HomeCatalogueCache
	epoch                 uint64
	pending, ready        bool
	prepared              *MC.Config
	controllerEverEnabled bool
	profile               string
	roots                 map[string]C.Proxy
	providers             map[string]P.ProxyProvider
}

var loadedHomeCatalogue homeCatalogueOwner

func (o *homeCatalogueOwner) clearLocked() {
	o.catalogue.Retire()
	o.pending = false
	o.ready = false
	o.prepared = nil
	o.profile = ""
	o.roots = nil
	o.providers = nil
}
func (o *homeCatalogueOwner) beginLocked() uint64 {
	o.clearLocked()
	if o.epoch == ^uint64(0) {
		return 0
	}
	o.epoch++
	o.pending = true
	return o.epoch
}
func (o *homeCatalogueOwner) beforeApplyLocked(epoch uint64, cfg *MC.Config) {
	// Upstream stops old controllers asynchronously. A config-only check
	// cannot prove revocation; never clear this process-lifetime taint.
	if cfg == nil || cfg.Controller == nil || !purposeControllerCompatible(cfg) {
		o.controllerEverEnabled = true
		o.catalogue.Retire()
		o.ready = false
		o.profile = ""
		o.roots = nil
		o.providers = nil
	}
	if epoch != 0 && epoch == o.epoch && o.pending {
		o.prepared = cfg
	}
}
func (o *homeCatalogueOwner) finishLocked(epoch uint64) {
	// Early return retires pending capability. A successfully published
	// receipt already consumed pending; don't revoke that.
	if epoch != 0 && epoch == o.epoch && o.pending {
		o.clearLocked()
	}
}
func (o *homeCatalogueOwner) publishLocked(epoch uint64, profile string, cfg *MC.Config) bool {
	if epoch == 0 || epoch != o.epoch || !o.pending {
		return false
	}
	prepared := o.prepared
	o.clearLocked()
	if prepared == nil || prepared != cfg || o.controllerEverEnabled || !profileIDPattern.MatchString(profile) || cfg == nil || cfg.Controller == nil || !purposeControllerCompatible(cfg) {
		return false
	}
	o.profile = profile
	o.roots = cfg.Proxies
	o.providers = cfg.Providers
	o.ready = true
	return true
}
