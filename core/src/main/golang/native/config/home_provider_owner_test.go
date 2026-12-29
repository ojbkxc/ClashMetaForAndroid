package config

import (
	MC "github.com/metacubex/mihomo/config"
	"testing"
)

const ownerTestUUID = "11111111-1111-4111-8111-111111111111"

func TestHomeCatalogueOwnerLifecycle(t *testing.T) {
	_, cfg, _ := parsedPurposeFixture(t)
	defer discardUnappliedConfig(cfg)
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	var o homeCatalogueOwner
	epoch := o.beginLocked()
	if o.publishLocked(epoch, ownerTestUUID, cfg) || o.ready {
		t.Fatal("published without apply boundary")
	}
	o.beforeApplyLocked(epoch, cfg)
	if o.publishLocked(epoch, ownerTestUUID, cfg) {
		t.Fatal("consumed epoch replayed")
	}
	next := o.beginLocked()
	o.beforeApplyLocked(next, cfg)
	different := *cfg
	if o.publishLocked(next, ownerTestUUID, &different) {
		t.Fatal("foreign config published")
	}
	epoch = o.beginLocked()
	o.beforeApplyLocked(epoch, cfg)
	if !o.publishLocked(epoch, ownerTestUUID, cfg) || !o.ready || o.profile != ownerTestUUID || o.roots["dynamic"] != cfg.Proxies["dynamic"] || o.providers["inline"] != cfg.Providers["inline"] {
		t.Fatal("exact current config missing")
	}
	o.finishLocked(epoch)
	if !o.ready {
		t.Fatal("successful receipt cleared")
	}
	next = o.beginLocked()
	if o.ready || o.profile != "" || o.roots != nil || o.providers != nil || o.publishLocked(epoch, ownerTestUUID, cfg) {
		t.Fatal("stale owner after load start")
	}
	o.finishLocked(epoch) // stale finalize must not consume new load
	o.beforeApplyLocked(next, cfg)
	if !o.publishLocked(next, ownerTestUUID, cfg) {
		t.Fatal("stale finalize retired new owner")
	}
	next = o.beginLocked()
	o.beforeApplyLocked(next, cfg)
	o.finishLocked(next) // default/failed load
	if o.ready || o.pending || o.publishLocked(next, ownerTestUUID, cfg) {
		t.Fatal("failed/default load resurrected owner")
	}
	next = o.beginLocked()
	o.beforeApplyLocked(next, cfg)
	if o.publishLocked(next, "profile-display-name", cfg) {
		t.Fatal("non UUID owner accepted")
	}
}
func TestHomeCatalogueOwnerControllerHistorySticky(t *testing.T) {
	_, cfg, _ := parsedPurposeFixture(t)
	defer discardUnappliedConfig(cfg)
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	for _, controller := range []*MC.Controller{
		nil, {ExternalController: "127.0.0.1:9090"}, {ExternalControllerTLS: "127.0.0.1:9443"}, {ExternalControllerUnix: "fixture.sock"}, {ExternalControllerPipe: "fixture-pipe"},
	} {
		var o homeCatalogueOwner
		safe := o.beginLocked()
		o.beforeApplyLocked(safe, cfg)
		if !o.publishLocked(safe, ownerTestUUID, cfg) {
			t.Fatal("clean initial owner refused")
		}
		external := *cfg
		external.Controller = controller
		next := o.beginLocked()
		o.beforeApplyLocked(next, &external)
		if !o.controllerEverEnabled || o.publishLocked(next, ownerTestUUID, &external) || o.ready {
			t.Fatal("external controller owner published")
		}
		clean := o.beginLocked()
		o.beforeApplyLocked(clean, cfg)
		if o.publishLocked(clean, ownerTestUUID, cfg) || o.ready || !o.controllerEverEnabled {
			t.Fatal("taint reset by config-only check")
		}
	}
}
func TestHomeCatalogueOwnerExhaustedEpochCannotReopen(t *testing.T) {
	var o homeCatalogueOwner
	o.epoch = ^uint64(0)
	o.ready = true
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	if n := o.beginLocked(); n != 0 || o.ready || o.pending {
		t.Fatal("owner epoch wrapped")
	}
	o.beforeApplyLocked(0, nil)
	if !o.controllerEverEnabled || o.publishLocked(0, ownerTestUUID, nil) {
		t.Fatal("exhausted epoch bypassed sticky gate")
	}
}
func TestHomeCatalogueOwnerActualDefaultController(t *testing.T) {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	cfg, err := MC.Parse([]byte{})
	if err != nil {
		t.Fatal("default parser rejected")
	}
	defer discardUnappliedConfig(cfg)
	if cfg.Controller == nil || !purposeControllerCompatible(cfg) {
		t.Fatal("default controller contract changed")
	}
	var o homeCatalogueOwner
	epoch := o.beginLocked()
	o.beforeApplyLocked(epoch, cfg)
	o.finishLocked(epoch)
	if o.controllerEverEnabled || o.ready || o.pending || o.prepared != nil || o.roots != nil || o.providers != nil {
		t.Fatal("safe default incorrectly tainted or published")
	}
}
