package tunnel

import (
	"slices"
	"sync"

	"github.com/metacubex/mihomo/tunnel/statistic"
)

func CloseAllConnections() {
	statistic.DefaultManager.Range(func(c statistic.Tracker) bool {
		_ = c.Close()
		return true
	})
}

type previousConnection struct {
	tracker statistic.Tracker
	chain   []string
}

// Capture the exact trackers routed through the old group before mutating its
// selection. A subsequent live-map walk could close connections already opened
// through the new node. TrackerInfo.Chain is the route recorded at creation.
func snapshotGroupConnections(name string, visit func(func(statistic.Tracker) bool)) []previousConnection {
	var previous []previousConnection
	visit(func(c statistic.Tracker) bool {
		info := c.Info()
		if info == nil {
			return true
		}
		for _, group := range info.Chain {
			if group == name {
				previous = append(previous, previousConnection{tracker: c, chain: slices.Clone([]string(info.Chain))})
				break
			}
		}
		return true
	})
	return previous
}

// Different old connections can shut down concurrently, but the number of
// workers is bounded and all closes complete before selection acknowledgment.
// Never close a replacement tracker, even if testing supplies a reused ID.
func closeConnectionSnapshot(previous []previousConnection, lookup func(string) statistic.Tracker) {
	workers := len(previous)
	if workers > 8 {
		workers = 8
	}
	if workers == 0 {
		return
	}
	closeStride := func(start int) {
		for index := start; index < len(previous); index += workers {
			old := previous[index]
			c := old.tracker
			if lookup(c.ID()) == c {
				info := c.Info()
				if info != nil && slices.Equal([]string(info.Chain), old.chain) {
					_ = c.Close()
				}
			}
		}
	}
	if workers == 1 {
		// The common single-connection case needs no worker or waitgroup.
		closeStride(0)
		return
	}
	var group sync.WaitGroup
	for worker := 1; worker < workers; worker++ {
		group.Add(1)
		go func(start int) {
			defer group.Done()
			closeStride(start)
		}(worker)
	}
	// The caller was already blocked pending acknowledgment; use it as one
	// of the bounded workers instead of dispatching unnecessary work.
	closeStride(0)
	group.Wait()
}

func prepareConnCloseByGroup(name string) func() {
	previous := snapshotGroupConnections(name, statistic.DefaultManager.Range)
	return func() { closeConnectionSnapshot(previous, statistic.DefaultManager.Get) }
}
