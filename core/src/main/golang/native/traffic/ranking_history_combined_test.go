package traffic

import (
	"encoding/json"
	"math"
	"strconv"
	"testing"
	"time"

	C "github.com/metacubex/mihomo/constant"
)

func TestHistoryCombinedOneScanPreservesDisplayAndCounters(t *testing.T) {
	SetGoConnectionDetailsEnabled(true)
	defer SetGoConnectionDetailsEnabled(false)
	serial := BeginRanking(false)
	defer EndRanking()
	info := tracked(rankingFixture("2001:db8::123"), C.Chain{"leaf"}, 7, 9)
	info.Start = time.Now()
	rankings.Open(info)
	before := rankings.current.Load().sequence
	raw, ok := ReadGoRankingHistoryCombined(serial)
	if !ok {
		t.Fatal("combined source unavailable")
	}
	var envelope struct {
		Scope            string
		Display, History json.RawMessage
	}
	if json.Unmarshal([]byte(raw), &envelope) != nil || envelope.Scope != "session-history-and-display-v1" {
		t.Fatal("invalid combined receipt")
	}
	var h rankingHistoryEnvelope
	if json.Unmarshal(envelope.History, &h) != nil || h.Sequence != strconv.FormatUint(before+1, 10) ||
		rankings.current.Load().sequence != before+1 || historyFind(h, "site", "") != (counts{7, 9}) {
		t.Fatal("wrong source sequence/counters")
	}
	// Display is the exact existing projection, including its IP display.
	// The separate privacy-limited history part does not replace it.
	if string(envelope.Display) != RankingSnapshot() {
		t.Fatal("display projection changed")
	}
	rankings.Close(info)
	info = tracked(rankingFixture("another.dev"), C.Chain{"other"}, math.MaxInt64, 1)
	info.Start = time.Now()
	rankings.Open(info)
	raw, ok = ReadGoRankingHistoryCombined(serial)
	if !ok || json.Unmarshal([]byte(raw), &envelope) != nil || string(envelope.History) != "null" ||
		string(envelope.Display) != RankingSnapshot() {
		t.Fatal("invalid history must preserve valid display only")
	}
}
