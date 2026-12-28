package tunnel

import (
	"sync/atomic"
	"testing"
	"time"

	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/tunnel/statistic"
)

type fixtureConnection struct {
	statistic.Tracker
	id      string
	info    statistic.TrackerInfo
	closed  atomic.Int32
	onClose func()
}

func (c *fixtureConnection) ID() string                   { return c.id }
func (c *fixtureConnection) Info() *statistic.TrackerInfo  { return &c.info }
func (c *fixtureConnection) Close() error {
	c.closed.Add(1)
	if c.onClose != nil {
		c.onClose()
	}
	return nil
}

func fixtureTracker(id string, chain ...string) *fixtureConnection {
	return &fixtureConnection{id: id, info: statistic.TrackerInfo{Chain: C.Chain(chain)}}
}

func TestNetworkHandoffKeepsNewAndReplacedConnections(t *testing.T) {
	cutoff := time.Now()
	old := fixtureTracker("old", "leaf", "selected")
	old.info.Start = cutoff.Add(-time.Minute)
	other := fixtureTracker("other")
	during := fixtureTracker("during")
	during.info.Start = cutoff.Add(time.Nanosecond)
	replaced := fixtureTracker("reused")
	gone := fixtureTracker("gone")
	previous := snapshotNetworkConnections(cutoff, func(visit func(statistic.Tracker) bool) {
		for _, c := range []*fixtureConnection{old, during, other, replaced, gone} {
			visit(c)
		}
	})
	after := fixtureTracker("new")
	replacement := fixtureTracker("reused")
	live := map[string]statistic.Tracker{
		"old": old, "other": other, "during": during, "new": after, "reused": replacement,
	}
	closeConnectionSnapshot(previous, func(id string) statistic.Tracker { return live[id] })
	if old.closed.Load() != 1 || other.closed.Load() != 1 {
		t.Fatal("old connections on all routes must close before handoff returns")
	}
	for _, c := range []*fixtureConnection{during, after, gone, replaced, replacement} {
		if c.closed.Load() != 0 {
			t.Fatalf("handoff closed a new, gone or replaced tracker %q", c.id)
		}
	}
}

func TestNetworkResetSnapshotsBeforeRefreshingAndWaitsForClose(t *testing.T) {
	manager := statistic.DefaultManager
	old := fixtureTracker("handoff-old")
	fresh := fixtureTracker("handoff-fresh")
	manager.Join(old)
	defer manager.Leave(old)
	defer manager.Leave(fresh)
	refreshes := 0
	ResetNetworkConnections(func() {
		refreshes++
		if old.closed.Load() != 0 {
			t.Fatal("old connection closed before caches were refreshed")
		}
		manager.Join(fresh)
	})
	if refreshes != 1 || old.closed.Load() != 1 || fresh.closed.Load() != 0 {
		t.Fatal("unexpected refresh count, unfinished old close or new traffic interrupted")
	}
}

func TestSelectionClosesOnlyExactPreSwitchConnections(t *testing.T) {
	old := fixtureTracker("old", "leaf", "selected")
	other := fixtureTracker("other", "leaf", "different")
	replaced := fixtureTracker("same-id", "selected")
	gone := fixtureTracker("gone", "selected")
	moved := fixtureTracker("moved", "selected")
	manager := map[string]statistic.Tracker{"old": old, "other": other, "same-id": replaced, "gone": gone, "moved": moved}
	visit := func(visit func(statistic.Tracker) bool) {
		for _, c := range manager {
			if !visit(c) {
				return
			}
		}
	}
	snapshot := snapshotGroupConnections("selected", visit)
	newTraffic := fixtureTracker("new", "selected")
	replacement := fixtureTracker("same-id", "selected")
	manager["new"] = newTraffic
	manager["same-id"] = replacement
	delete(manager, "gone")
	moved.info.Chain[0] = "different" // same tracker but a changed route is also excluded
	closeConnectionSnapshot(snapshot, func(id string) statistic.Tracker { return manager[id] })
	if old.closed.Load() != 1 || other.closed.Load() != 0 || replaced.closed.Load() != 0 ||
		gone.closed.Load() != 0 || newTraffic.closed.Load() != 0 || replacement.closed.Load() != 0 ||
		moved.closed.Load() != 0 {
		t.Fatal("closed a new, unrelated, replaced or already-gone connection")
	}
}

func TestSnapshotTakenBeforeSuccessfulSelectionAndClosedBeforeAck(t *testing.T) {
	current := "old"
	prepared, closed := false, false
	set := func(name string) error {
		if !prepared {
			t.Fatal("selection changed before snapshot")
		}
		current = name
		return nil
	}
	prepare := func(string) func() {
		if current != "old" {
			t.Fatal("snapshot captured new selection")
		}
		prepared = true
		return func() {
			if current != "new" {
				t.Fatal("closed before core accepted")
			}
			closed = true
		}
	}
	if !applyManualSelection("group", "new", set, prepare, func() bool { return current != "old" }) || !closed {
		t.Fatal("acknowledgment returned before old closes")
	}
}

func TestCloseWorkersAreBoundedAndComplete(t *testing.T) {
	var previous []previousConnection
	manager := map[string]statistic.Tracker{}
	entered := make(chan struct{}, 40)
	release := make(chan struct{})
	defer func() {
		select {
		case <-release:
		default:
			close(release)
		}
	}()
	var active, peak atomic.Int32
	for i := 0; i < 40; i++ {
		id := string(rune('A' + i))
		c := fixtureTracker(id, "selected")
		c.onClose = func() {
			n := active.Add(1)
			for old := peak.Load(); n > old; old = peak.Load() {
				if peak.CompareAndSwap(old, n) {
					break
				}
			}
			entered <- struct{}{}
			<-release
			active.Add(-1)
		}
		previous = append(previous, previousConnection{tracker: c, chain: []string{"selected"}})
		manager[id] = c
	}
	done := make(chan struct{})
	go func() {
		closeConnectionSnapshot(previous, func(id string) statistic.Tracker { return manager[id] })
		close(done)
	}()
	for i := 0; i < 8; i++ {
		select {
		case <-entered:
		case <-time.After(2 * time.Second):
			t.Fatal("did not start bounded parallel old-connection shutdown")
		}
	}
	select {
	case <-done:
		t.Fatal("acknowledged before closes finished")
	default:
	}
	close(release)
	select {
	case <-done:
	case <-time.After(2 * time.Second):
		t.Fatal("did not finish old-connection shutdown")
	}
	if peak.Load() > 8 {
		t.Fatalf("too many close workers: %d", peak.Load())
	}
	for _, c := range previous {
		if c.tracker.(*fixtureConnection).closed.Load() != 1 {
			t.Fatal("unfinished or duplicate close")
		}
	}
}

func TestSingleOldConnectionClosedBeforeReturn(t *testing.T) {
	old := fixtureTracker("old", "selected")
	n := 0
	lookup := func(id string) statistic.Tracker {
		n++
		if id != old.ID() {
			t.Fatalf("unexpected tracker ID: %s", id)
		}
		return old
	}
	closeConnectionSnapshot([]previousConnection{{tracker: old, chain: []string{"selected"}}}, lookup)
	if n != 1 || old.closed.Load() != 1 {
		t.Fatal("single tracker was missed, duplicated, or closed after return")
	}
}
