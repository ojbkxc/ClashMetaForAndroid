package traffic

import (
	"encoding/json"
	"fmt"
	"math"
	"strconv"
	"strings"
	"testing"
	"time"

	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/tunnel/statistic"
)

func rawHistorySnapshot() string { return rankingHistorySnapshot(rankings.current.Load(), false) }

func readHistory(t *testing.T) rankingHistoryEnvelope {
	t.Helper()
	var v rankingHistoryEnvelope
	raw := rawHistorySnapshot()
	if json.Unmarshal([]byte(raw), &v) != nil || len(raw) > activeByteLimit || v.Scope != "session-history-v1" || v.Serial == "" || v.Sequence == "" {
		t.Fatal("invalid full cumulative receipt")
	}
	return v
}

func historyFind(v rankingHistoryEnvelope, dimension, name string) counts {
	for _, r := range v.Entries {
		if r.Dimension == dimension && r.Name == name {
			return counts{r.Upload, r.Download}
		}
	}
	return counts{}
}

func TestHistoryFullStableCumulativeRows(t *testing.T) {
	BeginRanking(false)
	defer EndRanking()
	var active []*statistic.TrackerInfo
	for i := 0; i < 30; i++ {
		info := tracked(rankingFixture(fmt.Sprintf("h%d.dev", i)), C.Chain{fmt.Sprintf("node%d", i)}, 1, 2)
		info.Start = time.Now()
		rankings.Open(info)
		active = append(active, info)
	}
	before := readHistory(t)
	if len(before.Entries) != 61 || !before.Complete {
		t.Fatalf("full receipt rows: %d", len(before.Entries))
	}
	// Existing display remains bounded independently of durable input.
	if len(ranked(t, true)) != 41 {
		t.Fatal("UI top changed")
	}
	for _, info := range active {
		rankings.Close(info)
		rankings.Close(info)
	}
	after := readHistory(t)
	a, _ := strconv.ParseUint(before.Sequence, 10, 64)
	b, _ := strconv.ParseUint(after.Sequence, 10, 64)
	if before.Serial != after.Serial || b <= a || len(after.Entries) != len(before.Entries) {
		t.Fatal("session/sequence mismatch")
	}
	for _, r := range before.Entries {
		if historyFind(after, r.Dimension, r.Name) != (counts{r.Upload, r.Download}) {
			t.Fatal("closure changed observed counter")
		}
	}
	BeginRanking(false)
	next := readHistory(t)
	if next.Serial == after.Serial || len(next.Entries) != 0 {
		t.Fatal("generation leaked")
	}
	EndRanking()
	if rawHistorySnapshot() != "" {
		t.Fatal("retired session readable")
	}
}

func TestHistoryOverflowKeyDoesNotMoveAtClosure(t *testing.T) {
	BeginRanking(false)
	defer EndRanking()
	var active []*statistic.TrackerInfo
	for i := 0; i < 2050; i++ {
		if i == 2048 {
			_ = readHistory(t)
		}
		info := tracked(rankingFixture(fmt.Sprintf("h%d.dev", i)), C.Chain{"one"}, 1, 2)
		info.Start = time.Now()
		rankings.Open(info)
		active = append(active, info)
	}
	first := readHistory(t)
	if first.Complete || historyFind(first, "site", "") != (counts{2, 4}) || historyFind(first, "site", "h0.dev") != (counts{1, 2}) {
		t.Fatal("initial overflow unstable")
	}
	// Finish last and some first; regardless of map traversal, the same
	// session bucket retains exact totals, not a shifting top-K.
	for _, i := range []int{2049, 0, 2048, 1} {
		rankings.Close(active[i])
	}
	second := readHistory(t)
	if second.Complete || historyFind(second, "site", "") != (counts{2, 4}) || historyFind(second, "site", "h0.dev") != (counts{1, 2}) {
		t.Fatal("closure moved previously observed bucket")
	}
	for _, r := range first.Entries {
		if historyFind(second, r.Dimension, r.Name) != (counts{r.Upload, r.Download}) {
			t.Fatal("bucket drift")
		}
	}
}

func TestHistoryUnknownPrivacyAndSaturation(t *testing.T) {
	BeginRanking(false)
	defer EndRanking()
	for _, v := range []struct {
		host, node string
		upload     int64
	}{{"2001:db8::123", "bad/label", math.MaxInt64}, {"10.2.3.4", "other/label", 1}} {
		info := tracked(rankingFixture(v.host), C.Chain{v.node}, v.upload, 1)
		info.Start = time.Now()
		rankings.Open(info)
		rankings.Close(info)
	}
	v := readHistory(t)
	if v.Complete || len(v.Entries) != 3 {
		t.Fatal("expected three independent unknown axes with partial count")
	}
	for _, r := range v.Entries {
		if r.Name != "" || r.Upload != math.MaxInt64 || r.Download != 2 {
			t.Fatal("unknown collapse or saturation mismatch")
		}
	}
	raw := rawHistorySnapshot()
	for _, secret := range []string{"2001:db8::123", "10.2.3.4", "bad/label", "other/label"} {
		if strings.Contains(raw, secret) {
			t.Fatal("private raw label retained")
		}
	}
}

func TestHistoryZeroFlowsDoNotReserveIdentityCapacity(t *testing.T) {
	BeginRanking(false)
	defer EndRanking()
	for i := 0; i < 2200; i++ {
		info := tracked(rankingFixture(fmt.Sprintf("zero%d.dev", i)), C.Chain{fmt.Sprintf("zero%d", i)}, 0, 0)
		info.Start = time.Now()
		rankings.Open(info)
		rankings.Close(info)
	}
	if v := readHistory(t); len(v.Entries) != 0 || !v.Complete {
		t.Fatal("zero flow consumed history capacity")
	}
	// A live, uncharged tracker observed before traffic starts also must
	// not consume a slot or create an empty UI row.
	for i := 0; i < 2200; i++ {
		info := tracked(rankingFixture(fmt.Sprintf("livezero%d.dev", i)), C.Chain{fmt.Sprintf("livezero%d", i)}, 0, 0)
		info.Start = time.Now()
		rankings.Open(info)
	}
	if len(ranked(t, true)) != 0 {
		t.Fatal("nonzero UI rows for idle trackers")
	}
	info := tracked(rankingFixture("charged.dev"), C.Chain{"charged"}, 1, 2)
	info.Start = time.Now()
	rankings.Open(info)
	v := readHistory(t)
	if !v.Complete || historyFind(v, "site", "charged.dev") != (counts{1, 2}) || historyFind(v, "node", "charged") != (counts{1, 2}) {
		t.Fatal("charged identity lost")
	}
}
