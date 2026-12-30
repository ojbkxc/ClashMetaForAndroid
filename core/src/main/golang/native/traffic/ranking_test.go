package traffic

import (
	"encoding/json"
	"fmt"
	"math"
	"strings"
	"sync"
	"testing"
	"time"

	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/tunnel/statistic"
)

type rankedTCP struct{ C.Conn }

func (rankedTCP) RemoteDestination() string { return "" }
func (rankedTCP) Chains() C.Chain           { return C.Chain{"leaf", "group"} }
func (rankedTCP) ProviderChains() C.Chain   { return nil }
func (rankedTCP) Close() error              { return nil }

type rankedUDP struct{ C.PacketConn }

func (rankedUDP) RemoteDestination() string { return "" }
func (rankedUDP) Chains() C.Chain           { return C.Chain{"leaf", "group"} }
func (rankedUDP) ProviderChains() C.Chain   { return nil }
func (rankedUDP) Close() error              { return nil }
func rankingFixture(host string) *C.Metadata {
	return &C.Metadata{Type: C.TUN, Process: "org.example.browser", Uid: 12345, Host: host}
}
func ranked(t *testing.T, complete bool) []rankingLine {
	t.Helper()
	var v struct {
		Scope    string
		Complete bool
		Entries  []rankingLine
	}
	raw := RankingSnapshot()
	if json.Unmarshal([]byte(raw), &v) != nil || v.Scope != "session" || v.Complete != complete || len(raw) > activeByteLimit {
		t.Fatal("bad ranking")
	}
	return v.Entries
}
func TestRankingSettlesShortTCPAndUDPOnceAndCountsOnlyChargedFlows(t *testing.T) {
	BeginRanking(true)
	defer EndRanking()
	m := statistic.DefaultManager
	hidden := statistic.NewTCPTracker(rankedTCP{}, m, rankingFixture("hidden.example"), nil, 999, 22, false)
	hidden.Close()
	empty := statistic.NewUDPTracker(rankedUDP{}, m, rankingFixture("empty.example"), nil, 0, 0, true)
	empty.Close()
	if len(ranked(t, true)) != 0 {
		t.Fatal("zero/auxiliary traffic shown")
	}
	a := statistic.NewTCPTracker(rankedTCP{}, m, rankingFixture("API.Example.co.uk."), nil, 7, 9, true)
	defer a.Close()
	for i := 0; i < 3; i++ {
		rows := ranked(t, true)
		if len(rows) != 3 || rows[0].Upload != 7 || rows[0].Download != 9 {
			t.Fatal("repeated poll duplicated live bytes")
		}
	}
	a.Info().DownloadTotal.Add(11)
	b := statistic.NewUDPTracker(rankedUDP{}, m, rankingFixture("cdn.example.co.uk"), nil, 8, 10, true)
	b.Close()
	b.Close()
	check := func() {
		rows := ranked(t, true)
		if len(rows) != 3 || rows[0].UID != 12345 || rows[1].Name != "example.co.uk" || rows[2].Name != "leaf" {
			t.Fatalf("bad attribution %#v", rows)
		}
		for _, r := range rows {
			if r.Upload != 15 || r.Download != 30 {
				t.Fatal("unexpected counters")
			}
		}
	}
	check()
	a.Close()
	check()
}
func TestRankingExcludesStaleConnectionsAndDoesNotRetainPeerDetails(t *testing.T) {
	BeginRanking(true)
	defer EndRanking()
	a := statistic.NewTCPTracker(rankedTCP{}, statistic.DefaultManager, rankingFixture("old.example"), nil, 9, 8, true)
	BeginRanking(false)
	a.Close()
	if len(ranked(t, true)) > 0 {
		t.Fatal("previous generation leaked")
	}
	info := tracked(rankingFixture("https://private.example/path?token=abc"), C.Chain{"vless://private?"}, 1, 2)
	info.Start = time.Now()
	rankings.Open(info)
	rankings.Close(info)
	if len(ranked(t, true)) != 3 || strings.Contains(RankingSnapshot(), "private") || strings.Contains(RankingSnapshot(), "browser") {
		t.Fatal("unsafe labels")
	}
	EndRanking()
	if RankingSnapshot() != "" {
		t.Fatal("retained on stop")
	}
}
func TestRankingBoundedAndSaturating(t *testing.T) {
	BeginRanking(true)
	defer EndRanking()
	for i := 0; i < 2200; i++ {
		info := tracked(rankingFixture(fmt.Sprintf("h%d.dev", i)), C.Chain{"one"}, math.MaxInt64, 1)
		info.Start = time.Now()
		rankings.Open(info)
		rankings.Close(info)
	}
	rows := ranked(t, false)
	if len(rows) != 22 || rows[0].Upload != math.MaxInt64 || rows[0].Download != 2200 {
		t.Fatal("overflow or missing totals")
	}
	if rankSite("2001:db8::123") != "2001:db8::123" || rankSite("10.2.3.4") != "10.2.3.4" || rankSite("a.site.github.io") != "site.github.io" {
		t.Fatal("site identity")
	}
}
func TestRankingConcurrentSettlement(t *testing.T) {
	BeginRanking(false)
	defer EndRanking()
	batch := make([]*statistic.TrackerInfo, 500)
	for i := range batch {
		x := tracked(rankingFixture("test.com"), nil, 1, 1)
		x.Start = time.Now()
		batch[i] = x
		rankings.Open(x)
	}
	var wg sync.WaitGroup
	wg.Add(1)
	go func() {
		defer wg.Done()
		for _, x := range batch {
			rankings.Close(x)
		}
	}()
	for i := 0; i < 20; i++ {
		if ranked(t, true)[0].Upload != 500 {
			t.Error("flow lost during settlement")
		}
	}
	wg.Wait()
}
