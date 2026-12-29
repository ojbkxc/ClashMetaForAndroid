package traffic

import (
	"encoding/json"
	"math"
	"net/netip"
	"strings"
	"testing"

	"github.com/metacubex/mihomo/common/atomic"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/tunnel/statistic"
)

type testEnvelope struct {
	Scope    string        `json:"scope"`
	Complete bool          `json:"complete"`
	Entries  []activeEntry `json:"entries"`
}

func tracked(metadata *C.Metadata, chain C.Chain, upload, download int64) *statistic.TrackerInfo {
	return &statistic.TrackerInfo{
		Metadata: metadata, Chain: chain, UploadTotal: atomic.NewInt64(upload), DownloadTotal: atomic.NewInt64(download),
	}
}

func decode(t *testing.T, s string) testEnvelope {
	t.Helper()
	var result testEnvelope
	if err := json.Unmarshal([]byte(s), &result); err != nil || result.Scope != "active" || result.Entries == nil {
		t.Fatal("invalid active traffic envelope")
	}
	return result
}

func feed(rows ...*statistic.TrackerInfo) func(func(*statistic.TrackerInfo) bool) {
	return func(visit func(*statistic.TrackerInfo) bool) {
		for _, row := range rows {
			if !visit(row) {
				return
			}
		}
	}
}

func TestActiveTrackerSnapshotUsesRealCountersAndLeaf(t *testing.T) {
	m := &C.Metadata{
		Type: C.TUN, Process: "com.example.app", Host: "Example.TEST.", SniffHost: "other.invalid",
		Uid: 10203, InUser: "secret", RawSrcAddr: nil,
	}
	info := tracked(m, C.Chain{"真实线路2", "Auto", "Select"}, 91234, math.MaxInt64)
	info.RulePayload = "private rule payload"
	result := encodeActiveSnapshot(feed(info), true, activeRowLimit, activeByteLimit)
	r := decode(t, result)
	if !r.Complete || len(r.Entries) != 1 {
		t.Fatal("invalid coverage")
	}
	s := r.Entries[0]
	if s.Application != "com.example.app" || s.UID == nil || *s.UID != 10203 || s.Host != "example.test" ||
		s.Node != "真实线路2" || s.Upload != 91234 || s.Download != math.MaxInt64 {
		t.Fatal("real fields were lost")
	}
	if strings.Contains(result, "private rule") || strings.Contains(result, "secret") || strings.Contains(result, "Auto") || strings.Contains(result, "Select") {
		t.Fatal("non-essential raw connection metadata escaped")
	}
}

func TestActiveTrackerUnknownAndInvalidMetadata(t *testing.T) {
	inner := tracked(&C.Metadata{Type: C.INNER, Process: "com.example.fake", Uid: 1, Host: "https://account:password@example.invalid/"},
		C.Chain{"bad\nnode"}, 17, 22)
	noUid := tracked(&C.Metadata{Type: C.TUN, Process: "com.example.app", SniffHost: "TLS.EXAMPLE",
		DstIP: netip.MustParseAddr("192.0.2.3")}, nil, 0, 2)
	ip := tracked(&C.Metadata{Type: C.TUN, Process: "/path/not/package", Uid: math.MaxUint32,
		Host: "example.invalid:443", DstIP: netip.MustParseAddr("2001:db8::2")}, nil, 3, 4)
	r := decode(t, encodeActiveSnapshot(feed(inner, noUid, ip, nil, tracked(nil, nil, -1, 2)), true, activeRowLimit, activeByteLimit))
	if r.Complete || len(r.Entries) != 3 {
		t.Fatal("invalid rows must mark coverage partial")
	}
	if e := r.Entries[0]; e.Application != "" || e.UID != nil || e.Host != "" || e.Node != "" || e.Upload != 17 {
		t.Fatal("unknown fields must not drop traffic")
	}
	if e := r.Entries[1]; e.Application != "com.example.app" || e.UID != nil || e.Host != "tls.example" {
		t.Fatal("UID invented or sniff host lost")
	}
	if e := r.Entries[2]; e.Application != "" || e.UID != nil || e.Host != "2001:db8::2" {
		t.Fatal("invalid package/UID or IP")
	}
}

func TestActiveTrackerLimitsAndNoSyntheticHistory(t *testing.T) {
	row := tracked(&C.Metadata{Type: C.TUN, Host: "example.invalid"}, C.Chain{"node"}, 100, 200)
	visits := 0
	encoded := encodeActiveSnapshot(func(visit func(*statistic.TrackerInfo) bool) {
		for i := 0; i < activeRowLimit+100; i++ {
			visits++
			if !visit(row) {
				return
			}
		}
	}, true, activeRowLimit, activeByteLimit)
	r := decode(t, encoded)
	if visits != activeRowLimit+1 || r.Complete || len(r.Entries) != activeRowLimit || len(encoded) > activeByteLimit {
		t.Fatal("row bounds violated")
	}
	large := tracked(&C.Metadata{Type: C.TUN, Host: "example.invalid"}, C.Chain{strings.Repeat("界", 128)}, 1, 2)
	encoded = encodeActiveSnapshot(feed(large, large, large, large), true, activeRowLimit, 800)
	r = decode(t, encoded)
	if r.Complete || len(encoded) > 800 || len(r.Entries) == 4 {
		t.Fatal("byte bounds violated")
	}
	if empty := decode(t, encodeActiveSnapshot(feed(), true, activeRowLimit, activeByteLimit)); !empty.Complete || len(empty.Entries) != 0 {
		t.Fatal("closed connections must not be invented")
	}
}

// The fake connection is only a test tracker. Production ActiveSnapshot walks
// the real pinned upstream manager directly, including Join and Leave.
type fixtureTracker struct {
	C.Connection
	id   string
	info *statistic.TrackerInfo
}

func (f *fixtureTracker) ID() string                   { return f.id }
func (f *fixtureTracker) Info() *statistic.TrackerInfo { return f.info }
func (f *fixtureTracker) Close() error                 { return nil }

func TestProductionActiveSnapshotReadsLiveManagerWithoutHistory(t *testing.T) {
	f := &fixtureTracker{
		id:   "traffic-fixture-only",
		info: tracked(&C.Metadata{Type: C.TUN, Host: "fixture.invalid"}, C.Chain{"fixture-unique-leaf"}, 80, 90),
	}
	manager := statistic.DefaultManager
	manager.Join(f)
	defer manager.Leave(f)
	f.info.DownloadTotal.Add(10)
	observed := false
	for _, e := range decode(t, ActiveSnapshot()).Entries {
		if e.Node == "fixture-unique-leaf" {
			if e.Upload != 80 || e.Download != 100 || e.Host != "fixture.invalid" {
				t.Fatal("active manager counters or leaf mismatch")
			}
			observed = true
		}
	}
	if !observed {
		t.Fatal("live tracker missing")
	}
	manager.Leave(f)
	for _, e := range decode(t, ActiveSnapshot()).Entries {
		if e.Node == "fixture-unique-leaf" {
			t.Fatal("removed tracker was retained")
		}
	}
}

func TestFakeIPWithoutHostRemainsUnknown(t *testing.T) {
	ip := netip.MustParseAddr("198.18.0.10")
	for _, tc := range []struct {
		metadata *C.Metadata
		want     string
	}{
		{&C.Metadata{DNSMode: C.DNSFakeIP, DstIP: ip}, ""},
		{&C.Metadata{DNSMode: C.DNSFakeIP, DstIP: ip, Host: "https://secret@example.invalid"}, ""},
		{&C.Metadata{DNSMode: C.DNSFakeIP, DstIP: ip, Host: "Example.invalid"}, "example.invalid"},
		{&C.Metadata{DNSMode: C.DNSFakeIP, DstIP: ip, SniffHost: "sniff.invalid"}, "sniff.invalid"},
		{&C.Metadata{DNSMode: C.DNSNormal, DstIP: ip}, "198.18.0.10"},
	} {
		entry, ok := entryFromTracker(tracked(tc.metadata, nil, 12, 34), true)
		if !ok || entry.Host != tc.want || entry.Upload != 12 || entry.Download != 34 {
			t.Fatal("fake-IP fallback misrepresented a website or lost real counters")
		}
	}
}
