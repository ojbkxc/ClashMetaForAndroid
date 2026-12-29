package config

import "cfa/native/tunnel"

// Neither helper is exported or registered to C/JNI. Service will supply
// positive readiness under its own owner lock only after later review.
func (o *homeCatalogueOwner) readScopeLocked(profile string, ready uint64) (tunnel.HomeCatalogueScope, string) {
	if ready == 0 || !profileIDPattern.MatchString(profile) {
		return tunnel.HomeCatalogueScope{}, "unavailable"
	}
	if o.controllerEverEnabled {
		return tunnel.HomeCatalogueScope{}, "unsupported"
	}
	if !o.ready || o.epoch == 0 || o.profile != profile {
		return tunnel.HomeCatalogueScope{}, "unavailable"
	}
	return tunnel.HomeCatalogueScope{Profile: o.profile, OwnerEpoch: o.epoch, ReadyGeneration: ready, Roots: o.roots, Providers: o.providers}, ""
}
func tryReadHomeCatalogue(profile string, ready uint64, exclude bool, saved string, knownToken uint64) tunnel.HomeCatalogueRead {
	if !profileLoadLock.TryLock() {
		return tunnel.HomeCatalogueRead{Status: "busy"}
	}
	defer profileLoadLock.Unlock()
	scope, status := loadedHomeCatalogue.readScopeLocked(profile, ready)
	if status != "" {
		loadedHomeCatalogue.catalogue.Retire()
		return tunnel.HomeCatalogueRead{Status: status}
	}
	return loadedHomeCatalogue.catalogue.Read(scope, exclude, saved, knownToken)
}
func confirmHomeCatalogue(profile string, ready uint64, proof tunnel.HomeCatalogueProof) bool {
	if !profileLoadLock.TryLock() {
		return false
	}
	defer profileLoadLock.Unlock()
	s, status := loadedHomeCatalogue.readScopeLocked(profile, ready)
	if status != "" {
		loadedHomeCatalogue.catalogue.Retire()
		return false
	}
	return loadedHomeCatalogue.catalogue.Confirm(s, proof)
}
