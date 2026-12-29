package config

import (
	"cfa/native/tunnel"
	MT "github.com/metacubex/mihomo/tunnel"
	"maps"
	"reflect"
	"testing"
)

func TestActualHomeCatalogueReadUnderOwnerLock(t *testing.T) {
	const profile = "11111111-1111-4111-8111-111111111111"
	raw, cfg, _ := parsedPurposeFixture(t)
	profileLoadLock.Lock()
	oldProxies, oldProviders := MT.UpdateProxies(cfg.Proxies, cfg.Providers)
	oldMode := MT.Mode()
	MT.SetMode(MT.Rule)
	oldOwner := loadedHomeCatalogue
	loadedHomeCatalogue = homeCatalogueOwner{}
	t.Cleanup(func() {
		profileLoadLock.Lock()
		defer profileLoadLock.Unlock()
		loadedHomeCatalogue = oldOwner
		MT.UpdateProxies(oldProxies, oldProviders)
		MT.SetMode(oldMode)
		// The native measurements cache is a separate test process (no service);
		// invalidate and clear synthetic samples, do not forge old generation.
		tunnel.ConfigureNodeMeasurements(nil, nil, nil, nil)
		discardUnappliedConfig(cfg)
	})
	tunnel.ConfigureNodeMeasurements(raw.Proxy, cfg.Proxies, cfg.Providers, raw.ProxyProvider)
	epoch := loadedHomeCatalogue.beginLocked()
	loadedHomeCatalogue.beforeApplyLocked(epoch, cfg)
	if !loadedHomeCatalogue.publishLocked(epoch, profile, cfg) {
		profileLoadLock.Unlock()
		t.Fatal("fixture synthetic owner publish failed")
	}
	if busy := tryReadHomeCatalogue(profile, 7, false, "dynamic", 0); busy.Status != "busy" || busy.Node != nil || busy.Available {
		profileLoadLock.Unlock()
		t.Fatal("busy native read entered owner lock")
	}
	legacy := tunnel.QuerySelectedHomeProxy("dynamic")
	profileLoadLock.Unlock()
	if legacy == nil || legacy.Name != "provider-node" {
		t.Fatal("legacy actual fixture read missing")
	}
	first := tryReadHomeCatalogue(profile, 7, false, "dynamic", 0)
	if first.Status != "observed" || first.Mode != MT.Rule || !reflect.DeepEqual(first.Node, legacy) || !first.Available || first.Token == 0 || !reflect.DeepEqual(first.Names, []string{"provider-node"}) {
		t.Fatal("combined read changed original leaf or did not project real inline member")
	}
	if !confirmHomeCatalogue(profile, 7, first.Proof) || confirmHomeCatalogue(profile, 7, first.Proof) {
		t.Fatal("actual proof one-use failed")
	}
	next := tryReadHomeCatalogue(profile, 7, false, "dynamic", first.Token)
	if !next.Available || next.Token != first.Token || next.Names != nil || !reflect.DeepEqual(next.Node, legacy) {
		t.Fatal("same version reprojected/leaf changed")
	}
	if confirmHomeCatalogue(profile, 8, next.Proof) || confirmHomeCatalogue(profile, 7, next.Proof) {
		t.Fatal("stale service ready proof accepted")
	}
	active := tryReadHomeCatalogue(profile, 8, true, "dynamic", 0)
	if !active.Available || active.Token == next.Token {
		t.Fatal("new ready generation did not re-scope")
	}
	tunnel.InvalidateNodeDelays()
	if confirmHomeCatalogue(profile, 8, active.Proof) {
		t.Fatal("stale path generation confirmed")
	}
	fresh := tryReadHomeCatalogue(profile, 8, true, "dynamic", active.Token)
	if !fresh.Available || fresh.Token != active.Token || fresh.Names != nil {
		t.Fatal("new path needlessly rebuilt same catalogue")
	}
	profileLoadLock.Lock()
	changed := maps.Clone(cfg.Proxies)
	changed["dynamic"] = cfg.Proxies["static"]
	MT.UpdateProxies(changed, cfg.Providers)
	profileLoadLock.Unlock()
	if confirmHomeCatalogue(profile, 8, fresh.Proof) {
		t.Fatal("foreign root confirmed")
	}
	if stale := tryReadHomeCatalogue(profile, 8, true, "dynamic", fresh.Token); stale.Available || stale.Node != nil {
		t.Fatal("foreign registry escaped scoped read")
	}
	profileLoadLock.Lock()
	MT.UpdateProxies(cfg.Proxies, cfg.Providers)
	nextEpoch := loadedHomeCatalogue.beginLocked()
	loadedHomeCatalogue.beforeApplyLocked(nextEpoch, cfg)
	ok := loadedHomeCatalogue.publishLocked(nextEpoch, profile, cfg)
	profileLoadLock.Unlock()
	if !ok {
		t.Fatal("fresh fixture owner refused")
	}
	reload := tryReadHomeCatalogue(profile, 8, true, "dynamic", fresh.Token)
	if !reload.Available || reload.Token == fresh.Token || !reflect.DeepEqual(reload.Names, []string{"provider-node"}) {
		t.Fatal("new native load revived old token")
	}
	if other := tryReadHomeCatalogue("22222222-2222-4222-8222-222222222222", 8, true, "dynamic", 0); other.Available || other.Node != nil || other.Status != "unavailable" {
		t.Fatal("wrong profile observed")
	}
	// Explicit synthetic taint, no listener opened; previously safe metadata
	// becomes unavailable without changing actual legacy node selection.
	profileLoadLock.Lock()
	loadedHomeCatalogue.controllerEverEnabled = true
	loadedHomeCatalogue.catalogue.Retire()
	profileLoadLock.Unlock()
	if denied := tryReadHomeCatalogue(profile, 8, true, "dynamic", 0); denied.Status != "unsupported" || denied.Available || denied.Node != nil {
		t.Fatal("external controller history bypassed")
	}
	if got := tunnel.QuerySelectedHomeProxy("dynamic"); got == nil || got.Name != legacy.Name {
		t.Fatal("display-only gate changed existing read")
	}
}
