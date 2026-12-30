package config

import (
	"cfa/native/traffic"
	"math"
)

// This is an in-process association only, protected by profileLoadLock.
// Failed loads revoke history availability without changing live routing or
// the old active-rank display. Only a successful installed profile publishes.
type rankingHistoryOwner struct {
	profile string
	serial  uint64
}

var loadedRankingHistory rankingHistoryOwner

func (o *rankingHistoryOwner) clearLocked() {
	*o = rankingHistoryOwner{}
}

func (o *rankingHistoryOwner) publishLocked(profile string, serial uint64) {
	o.clearLocked()
	if profileIDPattern.MatchString(profile) && serial > 0 && serial <= math.MaxInt64 {
		o.profile, o.serial = profile, serial
	}
}

func (o *rankingHistoryOwner) readLocked(profile string, ready uint64, read func(uint64) (string, bool)) (string, bool) {
	if ready == 0 || ready > math.MaxInt64 || !profileIDPattern.MatchString(profile) ||
		o.profile != profile || o.serial == 0 {
		return "", false
	}
	return read(o.serial)
}

func tryReadGoRankingHistory(profile string, ready uint64, read func(uint64) (string, bool)) (string, bool) {
	if !profileLoadLock.TryLock() {
		return "", false
	}
	defer profileLoadLock.Unlock()
	return loadedRankingHistory.readLocked(profile, ready, read)
}

// TryReadGoRankingHistory is deliberately not a JNI/Binder endpoint yet.
// ready is a caller-confirmed host generation, NOT native proof of VPN
// readiness or the persisted history lease. The native proof is the exact
// current installed profile + process-local ranking serial. Android must
// independently confirm ready/owner/dataEpoch before and after the read.
func TryReadGoRankingHistory(profile string, ready uint64) (string, bool) {
	return tryReadGoRankingHistory(profile, ready, traffic.ReadGoRankingHistory)
}

// Same actual profile owner, one bounded native aggregate read. No lease or
// storage state is asserted by this source. The service confirms its own
// owner/data epoch and commits only the typed increments it prepared.
func TryReadGoRankingHistoryCombined(profile string, ready uint64) (string, bool) {
	return tryReadGoRankingHistory(profile, ready, traffic.ReadGoRankingHistoryCombined)
}
