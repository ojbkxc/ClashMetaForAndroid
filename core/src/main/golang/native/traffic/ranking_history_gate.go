package traffic

import (
	"sync/atomic"
)

// A nonzero-size allocation has unique identity while a reader holds it.
// Revoking then re-enabling the process cannot revive an in-flight receipt.
type historyReadPermit struct{ marker byte }
type historyReadGate struct {
	permit atomic.Pointer[historyReadPermit]
}

var goHistoryReader historyReadGate

func (g *historyReadGate) set(enabled bool) {
	if enabled {
		g.permit.Store(&historyReadPermit{marker: 1})
	} else {
		g.permit.Store(nil)
	}
}

func (g *historyReadGate) read(serial uint64, current func() *rankingSession,
	snapshot func(*rankingSession) string) (result string, ok bool) {
	permit := g.permit.Load()
	if permit == nil || serial == 0 {
		return "", false
	}
	defer func() {
		if recover() != nil {
			result, ok = "", false
		}
	}()
	session := current()
	if session == nil || session.serial != serial || session.historyPermit != permit {
		return "", false
	}
	raw := snapshot(session)
	if g.permit.Load() != permit || current() != session || len(raw) == 0 || len(raw) > activeByteLimit {
		return "", false
	}
	return raw, true
}

// ReadGoRankingHistory is the private process-local source read. The caller
// must first verify the loaded profile owner under the native config lock and
// later verify Android owner/generation/history epoch before durable commit.
// No public bridge is registered here; no traffic counters are consumed.
func ReadGoRankingHistory(serial uint64) (string, bool) {
	return goHistoryReader.read(serial, rankings.current.Load,
		func(s *rankingSession) string { return rankingHistorySnapshot(s, true) })
}

// Same-session combined display and history receipt for one authorized
// foreground read. The same permit and source limits apply to both parts.
func ReadGoRankingHistoryCombined(serial uint64) (string, bool) {
	return goHistoryReader.read(serial, rankings.current.Load, rankingCombinedSnapshot)
}
