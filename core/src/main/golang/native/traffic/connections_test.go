package traffic

import (
	"encoding/json"
	"math"
	"net/netip"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/gofrs/uuid/v5"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/tunnel/statistic"
)

func connectionFixture(t *testing.T, metadata *C.Metadata, chain C.Chain, upload, download int64) *statistic.TrackerInfo {
	t.Helper()
	id, err := uuid.NewV4()
	if err != nil {
		t.Fatal(err)
	}
	row := tracked(metadata, chain, upload, download)
	row.UUID = id
	return row
}

func connFeed(rows ...*statistic.TrackerInfo) func(func(string, *statistic.TrackerInfo) bool) {
	return func(visit func(string, *statistic.TrackerInfo) bool) {
		for _, row := range rows {
			id := ""
			if row != nil {
				id = row.UUID.String()
			}
			if !visit(id, row) {
				return
			}
		}
	}
}

func decodeConnections(t *testing.T, raw string) connectionEnvelope {
	t.Helper()
	var result connectionEnvelope
	if err := json.Unmarshal([]byte(raw), &result); err != nil || result.Scope != "active" ||
		result.Entries == nil || result.SampledAtEpochMs <= 0 {
		t.Fatal("invalid connection projection envelope")
	}
	return result
}

func TestConnectionSnapshotRealIdentityMatchFullChainAndCounters(t *testing.T) {
	m := &C.Metadata{Type: C.TUN, Process: "com.example.app", Uid: 10002,
		Host: "Example.TEST.", SrcIP: netip.MustParseAddr("192.0.2.10"), SrcPort: 60000,
		InUser: "fixture-auth", ProcessPath: "/private/fixture", RemoteDst: "fixture-endpoint"}
	info := connectionFixture(t, m, C.Chain{"实际节点2", "策略组", "主组"}, 500, math.MaxInt64)
	info.Rule, info.RulePayload = "DomainSuffix", "example.test"
	info.ProviderChain = C.Chain{"private-provider"}
	before := time.Now().UnixMilli()
	raw := encodeConnectionSnapshot(connFeed(info), true, connectionRowLimit, connectionByteLimit)
	got := decodeConnections(t, raw)
	after := time.Now().UnixMilli()
	if !got.Complete || len(got.Entries) != 1 || got.SampledAtEpochMs < before || got.SampledAtEpochMs > after {
		t.Fatal("bounds or actual clock")
	}
	row := got.Entries[0]
	if row.ID != info.UUID.String() || row.Application != m.Process || row.UID == nil || *row.UID != 10002 {
		t.Fatal("actual identity/candidate lost")
	}
	if row.Destination == nil || row.Destination.Kind != "DOMAIN" || row.Destination.Value != "example.test" {
		t.Fatal("destination misrepresented")
	}
	if row.MatchedRule == nil || row.MatchedRule.Type != "DomainSuffix" || row.MatchedRule.Payload != "example.test" {
		t.Fatal("actual match lost")
	}
	if row.Chain == nil || row.Chain.Order != "LEAF_FIRST" || strings.Join(row.Chain.Hops, ",") != "实际节点2,策略组,主组" {
		t.Fatal("actual hops lost or reversed")
	}
	if row.Upload == nil || *row.Upload != 500 || row.Download == nil || *row.Download != math.MaxInt64 {
		t.Fatal("real counters lost")
	}
	for _, forbidden := range []string{"192.0.2.10", "60000", "fixture-auth", "/private/fixture", "fixture-endpoint", "private-provider"} {
		if strings.Contains(raw, forbidden) {
			t.Fatal("non-display metadata leaked")
		}
	}
}

func TestConnectionUnknownFieldsDoNotInventDataOrDropIdentity(t *testing.T) {
	info := connectionFixture(t, &C.Metadata{
		Type: C.INNER, Process: "com.fake.app", Uid: 10002,
		Host:  "https://account:secret@fixture.invalid/path",
		DstIP: netip.MustParseAddr("198.18.0.42"), DNSMode: C.DNSFakeIP},
		C.Chain{"leaf", "https://secret@fixture.invalid"}, -1, 5)
	info.Rule, info.RulePayload = "ProcessPath", "/private/fixture/credential"
	raw := encodeConnectionSnapshot(connFeed(info), true, connectionRowLimit, connectionByteLimit)
	got := decodeConnections(t, raw)
	row := got.Entries[0]
	if !got.Complete || row.ID != info.UUID.String() ||
		row.Application != "" || row.UID != nil || row.Destination != nil || row.Chain != nil ||
		row.Upload != nil || row.Download != nil ||
		row.MatchedRule == nil || row.MatchedRule.Type != "ProcessPath" || row.MatchedRule.Payload != "" {
		t.Fatal("unknown/incomplete fields falsified")
	}
	for _, forbidden := range []string{"secret", "com.fake.app", "198.18.0.42", "/private/fixture", "leaf"} {
		if strings.Contains(raw, forbidden) {
			t.Fatal("sensitive or incomplete values escaped")
		}
	}
}

func TestConnectionDestinationKindsAndFakeIP(t *testing.T) {
	for _, tc := range []struct {
		metadata  C.Metadata
		kind, val string
	}{
		{C.Metadata{DstIP: netip.MustParseAddr("192.0.2.7")}, "IPV4", "192.0.2.7"},
		{C.Metadata{DstIP: netip.MustParseAddr("2001:db8::7")}, "IPV6", "2001:db8::7"},
		{C.Metadata{Host: "::ffff:192.0.2.7"}, "IPV4", "192.0.2.7"},
		{C.Metadata{Host: "198.18.0.7", SniffHost: "TLS.FIXTURE", DNSMode: C.DNSFakeIP}, "DOMAIN", "tls.fixture"},
		{C.Metadata{Host: "198.18.0.7", DNSMode: C.DNSFakeIP}, "", ""},
		{C.Metadata{DstIP: netip.MustParseAddr("fe80::1%wlan0")}, "", ""},
	} {
		got := actualConnectionDestination(&tc.metadata)
		if tc.kind == "" {
			if got != nil {
				t.Fatal("non-observed destination")
			}
		} else if got == nil || got.Kind != tc.kind || got.Value != tc.val {
			t.Fatal("literal/hostname kind mismatch")
		}
	}
}

func TestConnectionIdentityCompletenessAndBounds(t *testing.T) {
	info := connectionFixture(t, nil, nil, 0, 0)
	bad := connectionFixture(t, nil, nil, 0, 0)
	bad.UUID = uuid.Nil
	got := decodeConnections(t, encodeConnectionSnapshot(connFeed(info, info, bad, nil), true, connectionRowLimit, connectionByteLimit))
	if got.Complete || len(got.Entries) != 1 {
		t.Fatal("duplicate or invalid identity coverage")
	}
	if _, ok := connectionFromTracker(uuid.Nil.String(), info, true); ok {
		t.Fatal("mismatched tracker identity")
	}
	rows := make([]*statistic.TrackerInfo, connectionRowLimit+100)
	for i := range rows {
		rows[i] = connectionFixture(t, nil, nil, 0, 0)
	}
	visits := 0
	raw := encodeConnectionSnapshot(func(visit func(string, *statistic.TrackerInfo) bool) {
		for _, row := range rows {
			visits++
			if !visit(row.UUID.String(), row) {
				return
			}
		}
	}, true, connectionRowLimit, connectionByteLimit)
	got = decodeConnections(t, raw)
	if got.Complete || len(got.Entries) != connectionRowLimit || visits != connectionRowLimit+1 ||
		len(raw) > connectionByteLimit {
		t.Fatal("bounded row count violated")
	}
	large := connectionFixture(t, nil, C.Chain{strings.Repeat("界", 128), "policy"}, 1, 2)
	raw = encodeConnectionSnapshot(connFeed(large), true, connectionRowLimit, 300)
	got = decodeConnections(t, raw)
	if got.Complete || len(got.Entries) != 0 || len(raw) > 300 {
		t.Fatal("byte limit was violated")
	}
}

func TestConnectionChainNoTruncationAndRulePayloadPrivacy(t *testing.T) {
	chain := C.Chain{"leaf"}
	for len(chain) < 9 {
		chain = append(chain, "group")
	}
	if actualConnectionChain(chain) != nil {
		t.Fatal("truncated chain presented as actual")
	}
	if actualConnectionChain(C.Chain{"leaf", strings.Repeat("😀", 65)}) != nil {
		t.Fatal("UTF-16 bounds violated")
	}
	if actualConnectionChain(C.Chain{"leaf", "node\u202e"}) != nil {
		t.Fatal("format control escaped")
	}
	for _, tc := range []struct{ kind, payload, want string }{
		{"Domain", "Example.TEST", "example.test"},
		{"DomainSuffix", "https://secret@fixture.invalid", ""},
		{"Domain", "192.0.2.7", ""},
		{"DomainRegex", "secret.*", ""},
		{"AND", "((PROCESS-NAME,secret),(UID,10001))", ""},
		{"Uid", "com.fixture", ""},
	} {
		r := actualConnectionRule(tc.kind, tc.payload)
		if r == nil || r.Type != tc.kind || r.Payload != tc.want {
			t.Fatal("rule shape or allowlist mismatch")
		}
	}
	if actualConnectionRule("unknown raw expression", "anything") != nil {
		t.Fatal("unknown type accepted")
	}
}

func TestProductionConnectionSnapshotActualTrackerManagerLifecycle(t *testing.T) {
	info := connectionFixture(t, &C.Metadata{Type: C.TUN, Host: "fixture.invalid"},
		C.Chain{"fixture-leaf", "fixture-outer"}, 12, 36)
	info.Rule, info.RulePayload = "Domain", "fixture.invalid"
	tracker := &fixtureTracker{id: info.UUID.String(), info: info}
	statistic.DefaultManager.Join(tracker)
	defer statistic.DefaultManager.Leave(tracker)
	info.DownloadTotal.Add(7)
	found := false
	for _, row := range decodeConnections(t, ConnectionSnapshot()).Entries {
		if row.ID == tracker.ID() {
			found = true
			if row.Download == nil || *row.Download != 43 || row.Chain == nil ||
				len(row.Chain.Hops) != 2 || row.MatchedRule == nil {
				t.Fatal("production path lost actual tracker fields")
			}
		}
	}
	if !found {
		t.Fatal("joined live tracker missing")
	}
	statistic.DefaultManager.Leave(tracker)
	for _, row := range decodeConnections(t, ConnectionSnapshot()).Entries {
		if row.ID == tracker.ID() {
			t.Fatal("finished tracker retained")
		}
	}
}

func TestConnectionSnapshotNeverAttributesNonAndroidProcess(t *testing.T) {
	info := connectionFixture(t, &C.Metadata{Type: C.TUN, Process: "com.fixture", Uid: 10001}, nil, 0, 0)
	row, ok := connectionFromTracker(info.UUID.String(), info, false)
	if !ok || row.Application != "" || row.UID != nil {
		t.Fatal("desktop process asserted as Android package")
	}
}

func TestConnectionSnapshotExactCountAndEightMiBProductionBound(t *testing.T) {
	for _, count := range []int{0, 20, 500, 4096} {
		rows := make([]*statistic.TrackerInfo, count)
		for i := range rows {
			rows[i] = connectionFixture(t, nil, nil, 0, int64(i))
		}
		raw := encodeConnectionSnapshot(connFeed(rows...), true, connectionRowLimit, connectionByteLimit)
		got := decodeConnections(t, raw)
		if !got.Complete || len(got.Entries) != count || len(raw) > connectionByteLimit {
			t.Fatalf("exact count %d misrepresented", count)
		}
	}
	largeChain := make(C.Chain, connectionChainLimit)
	for i := range largeChain {
		largeChain[i] = strings.Repeat("界", 128)
	}
	rows := make([]*statistic.TrackerInfo, connectionRowLimit)
	for i := range rows {
		rows[i] = connectionFixture(t, nil, largeChain, 0, 0)
	}
	raw := encodeConnectionSnapshot(connFeed(rows...), true, connectionRowLimit, connectionByteLimit)
	got := decodeConnections(t, raw)
	if got.Complete || len(got.Entries) == 0 || len(got.Entries) == connectionRowLimit || len(raw) > connectionByteLimit {
		t.Fatal("production 8MiB envelope byte limit violated")
	}
	for _, entry := range got.Entries {
		if entry.Chain == nil || len(entry.Chain.Hops) != connectionChainLimit {
			t.Fatal("partial chain returned at size boundary")
		}
	}
}

func BenchmarkConnectionSnapshot(b *testing.B) {
	for _, count := range []int{20, 500, 4096} {
		b.Run(strconv.Itoa(count), func(b *testing.B) {
			rows := make([]*statistic.TrackerInfo, count)
			for i := range rows {
				id, err := uuid.NewV4()
				if err != nil {
					b.Fatal(err)
				}
				rows[i] = tracked(&C.Metadata{Type: C.TUN, Host: "fixture.invalid"}, C.Chain{"leaf", "group"}, int64(i), 100)
				rows[i].UUID = id
				rows[i].Rule, rows[i].RulePayload = "Domain", "fixture.invalid"
			}
			b.ReportAllocs()
			b.ResetTimer()
			for i := 0; i < b.N; i++ {
				_ = encodeConnectionSnapshot(connFeed(rows...), true, connectionRowLimit, connectionByteLimit)
			}
		})
	}
}
