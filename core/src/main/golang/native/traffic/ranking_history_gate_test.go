package traffic

import (
	"strings"
	"testing"
)

func TestHistoryReadPermitAndSessionFence(t *testing.T) {
	var gate historyReadGate
	current := &rankingSession{serial: 7}
	readCurrent := func() *rankingSession { return current }
	calls := 0
	read := func(*rankingSession) string { calls++; return "private bounded receipt" }
	reject := func(serial uint64, fn func(*rankingSession) string) {
		t.Helper()
		if raw, ok := gate.read(serial, readCurrent, fn); raw != "" || ok {
			t.Fatal("stale/private receipt accepted")
		}
	}
	reject(7, read)
	gate.set(true)
	current.historyPermit = gate.permit.Load()
	reject(8, read)
	reject(0, read)
	if calls != 0 {
		t.Fatal("unowned source sampled")
	}
	if raw, ok := gate.read(7, readCurrent, read); !ok || raw == "" || calls != 1 {
		t.Fatal("one exact session read expected")
	}
	reject(7, func(*rankingSession) string { gate.set(false); gate.set(true); return "old permit" })
	// Even a fresh query cannot revive the prior init-bound session.
	reject(7, read)
	current.historyPermit = gate.permit.Load() // synthetic new owner setup
	reject(7, func(*rankingSession) string {
		current = &rankingSession{serial: 8, historyPermit: gate.permit.Load()}
		return "old session"
	})
	reject(8, func(*rankingSession) string { panic("private diagnostic text") })
	reject(8, func(*rankingSession) string { return "" })
	reject(8, func(*rankingSession) string { return strings.Repeat("x", activeByteLimit+1) })
	gate.set(false)
	reject(8, read)
}

func TestHistoryConservationRejectsUnrepresentableCumulativeTotals(t *testing.T) {
	good := []rankingLine{{"app", "", 0, 7, 9}, {"site", "", 0, 7, 9}, {"node", "", 0, 7, 9}}
	if !historyConserved(good) || !historyConserved(nil) {
		t.Fatal("balanced or empty sample rejected")
	}
	good[2].Upload++
	if historyConserved(good) {
		t.Fatal("asymmetric axis accepted")
	}
	over := []rankingLine{{"app", "a", 1, 9223372036854775807, 1}, {"app", "b", 2, 1, 1},
		{"site", "", 0, 9223372036854775807, 2}, {"node", "", 0, 9223372036854775807, 2}}
	if historyConserved(over) || historyConserved([]rankingLine{{"flow", "", 0, 1, 1}}) {
		t.Fatal("unrepresentable total accepted")
	}
}

func TestHistoryRealSessionReaderRetiresWithoutConsumingCounters(t *testing.T) {
	SetGoConnectionDetailsEnabled(true)
	defer SetGoConnectionDetailsEnabled(false)
	serial := BeginRanking(false)
	defer EndRanking()
	read := func() string {
		raw, ok := ReadGoRankingHistory(serial)
		if !ok {
			t.Fatal("ready session rejected")
		}
		return raw
	}
	first, second := read(), read()
	if first == second {
		t.Fatal("source sequence did not advance")
	}
	SetGoConnectionDetailsEnabled(false)
	if raw, ok := ReadGoRankingHistory(serial); raw != "" || ok {
		t.Fatal("import-only read accepted")
	}
	SetGoConnectionDetailsEnabled(true)
	if raw, ok := ReadGoRankingHistory(serial); raw != "" || ok {
		t.Fatal("old init session revived")
	}
	next := BeginRanking(false)
	if next == serial {
		t.Fatal("session serial reused")
	}
	if raw, ok := ReadGoRankingHistory(serial); raw != "" || ok {
		t.Fatal("retired session exposed")
	}
	if raw, ok := ReadGoRankingHistory(next); raw == "" || !ok {
		t.Fatal("new init session unavailable")
	}
}
