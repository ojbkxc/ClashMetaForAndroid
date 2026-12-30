package config

import "testing"

const historyFixtureProfile = "12345678-abcd-4abc-8abc-123456789012"
const anotherHistoryFixtureProfile = "22345678-abcd-4abc-8abc-123456789012"

func TestRankingHistoryProfileOwnerPublishedAndRetired(t *testing.T) {
	var owner rankingHistoryOwner
	calls := 0
	read := func(serial uint64) (string, bool) {
		calls++
		if serial != 37 {
			t.Fatal("wrong native serial")
		}
		return "synthetic receipt", true
	}
	reject := func(profile string, ready uint64) {
		t.Helper()
		if raw, ok := owner.readLocked(profile, ready, read); raw != "" || ok {
			t.Fatal("unowned profile accepted")
		}
	}
	reject(historyFixtureProfile, 1)
	owner.publishLocked("invalid", 37)
	reject(historyFixtureProfile, 1)
	owner.publishLocked(historyFixtureProfile, 0)
	reject(historyFixtureProfile, 1)
	owner.publishLocked(historyFixtureProfile, 37)
	reject(anotherHistoryFixtureProfile, 1)
	reject(historyFixtureProfile, 0)
	if calls != 0 {
		t.Fatal("unowned data sampled")
	}
	if raw, ok := owner.readLocked(historyFixtureProfile, 1, read); !ok || raw == "" || calls != 1 {
		t.Fatal("valid owner rejected")
	}
	owner.clearLocked() // same invalidation as any genuine load attempt
	reject(historyFixtureProfile, 1)
}

func TestRankingHistoryProfileTryLockAndExactRead(t *testing.T) {
	// Preserve unrelated configuration fixture state; no loading, provider
	// refresh, traffic or process initialization is performed.
	profileLoadLock.Lock()
	old := loadedRankingHistory
	loadedRankingHistory.publishLocked(historyFixtureProfile, 37)
	calls := 0
	read := func(serial uint64) (string, bool) {
		calls++
		if serial != 37 {
			t.Fatal("wrong serial")
		}
		return "synthetic", true
	}
	raw, ok := tryReadGoRankingHistory(historyFixtureProfile, 2, read)
	profileLoadLock.Unlock()
	t.Cleanup(func() { profileLoadLock.Lock(); loadedRankingHistory = old; profileLoadLock.Unlock() })
	if raw != "" || ok || calls != 0 {
		t.Fatal("busy owner sampled")
	}
	if raw, ok := tryReadGoRankingHistory(historyFixtureProfile, 2, read); !ok || raw == "" || calls != 1 {
		t.Fatal("loaded scope not read exactly once")
	}
	if raw, ok := tryReadGoRankingHistory(anotherHistoryFixtureProfile, 2, read); raw != "" || ok || calls != 1 {
		t.Fatal("different profile sampled")
	}
}

func TestRankingHistoryInvalidPolicyRetiresHistoryOwner(t *testing.T) {
	profileLoadLock.Lock()
	old := loadedRankingHistory
	loadedRankingHistory.publishLocked(historyFixtureProfile, 37)
	profileLoadLock.Unlock()
	t.Cleanup(func() { profileLoadLock.Lock(); loadedRankingHistory = old; profileLoadLock.Unlock() })
	// Invalid JSON is rejected before parsing/applying any engine config.
	if err := LoadWithPurposeRoutes(historyFixtureProfile, "{"); err == nil {
		t.Fatal("invalid policy accepted")
	}
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	if loadedRankingHistory.serial != 0 {
		t.Fatal("failed load left history capability published")
	}
}
