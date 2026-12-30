package traffic

import (
	"encoding/json"
	"math"
	"net/netip"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"cfa/native/app"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/constant/features"
	"github.com/metacubex/mihomo/tunnel/statistic"
	"golang.org/x/net/publicsuffix"
)

// One memory-only ledger per loaded profile. Tracker counters are already
// cumulative. Read live counters once per snapshot and settle each departing
// tracker exactly once, including connections that never span a UI refresh.
type rankingObserver struct {
	current atomic.Pointer[rankingSession]
}

var rankings rankingObserver
var rankingSerial atomic.Uint64

func init() { statistic.DefaultManager.MobileTraffic = &rankings }

type rankingSession struct {
	mu            sync.Mutex
	since         time.Time
	serial        uint64
	sequence      uint64
	historyPermit *historyReadPermit
	resolveApp    bool
	live          map[*statistic.TrackerInfo]labels
	closed        totals
}

type identity struct {
	Name string
	UID  int32
}
type labels struct {
	App        identity
	Site, Node string
}
type counts struct{ Upload, Download int64 }
type totals struct {
	axes    [3]map[identity]counts
	partial bool
}

func newTotals() totals {
	var t totals
	for i := range t.axes {
		t.axes[i] = make(map[identity]counts)
	}
	return t
}

// Serial is process-local. The host additionally requires an owner epoch,
// loaded profile and ready generation; it must never persist this as a lease.
func nextRankingSerial() uint64 {
	for {
		current := rankingSerial.Load()
		if current >= math.MaxInt64 {
			return 0
		}
		if rankingSerial.CompareAndSwap(current, current+1) {
			return current + 1
		}
	}
}

func BeginRanking(resolveApp bool) uint64 {
	serial := nextRankingSerial()
	rankings.current.Store(&rankingSession{
		since: time.Now(), serial: serial, resolveApp: resolveApp,
		historyPermit: goHistoryReader.permit.Load(),
		live:          make(map[*statistic.TrackerInfo]labels), closed: newTotals(),
	})
	return serial
}
func EndRanking() { rankings.current.Store(nil) }

func rankSite(host string) string {
	if host == "" {
		return ""
	}
	if ip, err := netip.ParseAddr(host); err == nil {
		return ip.Unmap().String()
	}
	if site, err := publicsuffix.EffectiveTLDPlusOne(host); err == nil {
		return site
	}
	return host
}

func (r *rankingObserver) Open(info *statistic.TrackerInfo) {
	s := r.current.Load()
	if s == nil || info == nil || info.Start.Before(s.since) {
		return
	}
	m := info.Metadata
	if m != nil && m.Type == C.INNER {
		return
	}
	row, ok := entryFromTracker(info, features.CMFA)
	if !ok {
		return
	}
	var owner identity
	if s.resolveApp && m != nil && m.Type == C.TUN {
		owner.Name = row.Application
		if row.UID != nil {
			owner.UID = *row.UID
		}
		// Strict process mode often leaves Process empty. Look up the socket
		// once while it exists. Never mutate routing metadata or query procfs.
		if owner.Name == "" && owner.UID == 0 && app.PlatformVersion() >= 29 &&
			m.RawSrcAddr != nil && m.RawDstAddr != nil {
			if uid := app.QuerySocketUid(m.RawSrcAddr, m.RawDstAddr); uid > 0 && uid <= math.MaxInt32 {
				owner.UID = int32(uid)
			}
		}
		if owner.Name == "" && owner.UID > 0 {
			if name := app.QueryAppByUid(int(owner.UID)); packageCandidate(name) {
				owner.Name = name
			}
		}
		if owner.Name == "" {
			owner.UID = 0
		}
	}
	if strings.ContainsAny(row.Node, "@?#=") || strings.Contains(row.Node, "://") {
		row.Node = ""
	}
	key := labels{App: owner, Site: strings.Clone(rankSite(row.Host)), Node: row.Node}
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(s.live) >= activeRowLimit {
		s.closed.partial = true
		return
	}
	// Keep labels until the first positive sample, not necessarily Open.
	if _, exists := s.live[info]; exists {
		s.closed.partial = true
		return
	}
	s.live[info] = key
}

func (r *rankingObserver) Close(info *statistic.TrackerInfo) {
	s := r.current.Load()
	if s == nil {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if key, ok := s.live[info]; ok {
		up, down := info.UploadTotal.Load(), info.DownloadTotal.Load()
		if up < 0 || down < 0 {
			s.closed.partial = true
		} else if up > 0 || down > 0 {
			key = s.closed.reserve(key)
			s.closed.addCounts(key, up, down)
		}
		delete(s.live, info)
	}
}

func plus(a, b int64) int64 {
	if math.MaxInt64-a < b {
		return math.MaxInt64
	}
	return a + b
}

// reserve assigns a stable key at the first positive sample. A zero-byte
// tracker consumes no axis capacity. It runs under s.mu and is idempotent
// even when the assigned key is the overflow/unknown identity.
func (t *totals) reserve(key labels) labels {
	ids := [3]identity{key.App, {Name: key.Site}, {Name: key.Node}}
	for i, id := range ids {
		axis := t.axes[i]
		if _, ok := axis[id]; !ok {
			if id != (identity{}) && len(axis) >= [3]int{128, 2048, 512}[i] {
				id = identity{}
				t.partial = true
			}
			if _, exists := axis[id]; !exists {
				axis[id] = counts{}
			}
		}
		ids[i] = id
	}
	return labels{App: ids[0], Site: ids[1].Name, Node: ids[2].Name}
}

// The three independent maps retain no app-to-domain browsing relationships.
// Overflow is folded into an unattributed bucket and explicitly flagged.
func (t *totals) addCounts(key labels, up, down int64) {
	// Every key was reserved in s.closed before adding it to either map.
	// Do not apply capacity independently to a live snapshot.
	for i, id := range [3]identity{key.App, {Name: key.Site}, {Name: key.Node}} {
		axis := t.axes[i]
		old := axis[id]
		if math.MaxInt64-old.Upload < up || math.MaxInt64-old.Download < down {
			t.partial = true
		}
		axis[id] = counts{plus(old.Upload, up), plus(old.Download, down)}
	}
}

func (s *rankingSession) snapshot() totals {
	sample, _, _ := s.snapshotWithSequence()
	return sample
}

func (s *rankingSession) snapshotWithSequence() (totals, uint64, time.Time) {
	s.mu.Lock()
	defer s.mu.Unlock()
	sample := newTotals()
	sample.partial = s.closed.partial
	for i, axis := range s.closed.axes {
		for id, c := range axis {
			sample.axes[i][id] = c
		}
	}
	for info, key := range s.live {
		up, down := info.UploadTotal.Load(), info.DownloadTotal.Load()
		if up < 0 || down < 0 {
			sample.partial = true
			continue
		}
		if up == 0 && down == 0 {
			continue
		}
		key = s.closed.reserve(key)
		s.live[info] = key
		sample.addCounts(key, up, down)
	}
	sample.partial = sample.partial || s.closed.partial
	// Preserve error/overflow evidence after later tracker retirement.
	s.closed.partial = s.closed.partial || sample.partial
	if s.sequence >= math.MaxInt64 {
		return sample, 0, time.Now()
	}
	s.sequence++
	return sample, s.sequence, time.Now()
}

type rankingLine struct {
	Dimension string `json:"dimension"`
	Name      string `json:"name"`
	UID       int32  `json:"uid,omitempty"`
	Upload    int64  `json:"upload"`
	Download  int64  `json:"download"`
}

func RankingSnapshot() string {
	s := rankings.current.Load()
	if s == nil {
		return ""
	}
	sample := s.snapshot()
	encoded := encodeRankingDisplay(sample)
	if len(encoded) == 0 || rankings.current.Load() != s {
		return ""
	}
	return string(encoded)
}

// Encode exactly the ordinary display projection from an already sampled
// aggregate; a combined history read must not walk live trackers twice.
func encodeRankingDisplay(sample totals) []byte {
	entries := make([]rankingLine, 0, 170)
	for i, axis := range sample.axes {
		lines := make([]rankingLine, 0, len(axis))
		for id, c := range axis {
			if c.Upload == 0 && c.Download == 0 {
				continue
			}
			name := id.Name
			lines = append(lines, rankingLine{[3]string{"app", "site", "node"}[i], name, id.UID, c.Upload, c.Download})
		}
		sort.Slice(lines, func(i, j int) bool {
			a, b := lines[i], lines[j]
			x, y := plus(a.Upload, a.Download), plus(b.Upload, b.Download)
			if x != y {
				return x > y
			}
			if a.Name != b.Name {
				return a.Name < b.Name
			}
			return a.UID < b.UID
		})
		// Verify all bounded package candidates on Android before taking top 20.
		if i != 0 && len(lines) > 20 {
			lines = lines[:20]
		}
		entries = append(entries, lines...)
	}
	encoded, err := json.Marshal(struct {
		Scope    string        `json:"scope"`
		Complete bool          `json:"complete"`
		Entries  []rankingLine `json:"entries"`
	}{"session", !sample.partial, entries})
	if err != nil || len(encoded) > activeByteLimit {
		return nil
	}
	return encoded
}
