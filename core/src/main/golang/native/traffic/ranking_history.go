package traffic

import (
	"encoding/json"
	"math"
	"net/netip"
	"sort"
	"strconv"

	"golang.org/x/net/publicsuffix"
)

// This is a private, process-local cumulative aggregate, not a durable ledger.
// The host must bind it to a confirmed loaded profile, service owner, ready
// generation and its own clear epoch before consuming any positive deltas.
type rankingHistoryEnvelope struct {
	Scope            string        `json:"scope"`
	Serial           string        `json:"serial"`
	Sequence         string        `json:"sequence"`
	StartedAtEpochMs int64         `json:"startedAtEpochMs"`
	SampledAtEpochMs int64         `json:"sampledAtEpochMs"`
	Complete         bool          `json:"complete"`
	Entries          []rankingLine `json:"entries"`
}

// Only bounded registrable domains are eligible for durable aggregation.
// An address, unavailable domain or unsafe node label is an unknown bucket,
// not a raw destination or a reason to omit its bytes.
func historyIdentity(axis int, id identity) identity {
	switch axis {
	case 0:
		if !packageCandidate(id.Name) || id.UID < 0 {
			return identity{}
		}
		return id
	case 1:
		host := boundedHost(id.Name)
		if _, err := netip.ParseAddr(host); err == nil {
			return identity{}
		}
		site, err := publicsuffix.EffectiveTLDPlusOne(host)
		if err != nil || len(site) > 128 {
			return identity{}
		}
		return identity{Name: site}
	case 2:
		if safeConnectionLabel(id.Name) {
			return identity{Name: id.Name}
		}
	}
	return identity{}
}

// All positive rows, not a changing top-k list. Collapse unsafe names to
// unknown deterministically, without retaining any relationship between axes.
func historyLines(sample totals) ([]rankingLine, bool) {
	entries := make([]rankingLine, 0, len(sample.axes[0])+len(sample.axes[1])+len(sample.axes[2]))
	complete := !sample.partial
	for i, axis := range sample.axes {
		canonical := make(map[identity]counts, len(axis))
		for id, c := range axis {
			if c.Upload == 0 && c.Download == 0 {
				continue
			}
			if c.Upload < 0 || c.Download < 0 {
				complete = false
				continue
			}
			k := historyIdentity(i, id)
			old := canonical[k]
			if math.MaxInt64-old.Upload < c.Upload || math.MaxInt64-old.Download < c.Download {
				complete = false
			}
			canonical[k] = counts{plus(old.Upload, c.Upload), plus(old.Download, c.Download)}
		}
		rows := make([]rankingLine, 0, len(canonical))
		for id, c := range canonical {
			rows = append(rows, rankingLine{[3]string{"app", "site", "node"}[i], id.Name, id.UID, c.Upload, c.Download})
		}
		sort.Slice(rows, func(a, b int) bool {
			if rows[a].Name != rows[b].Name {
				return rows[a].Name < rows[b].Name
			}
			return rows[a].UID < rows[b].UID
		})
		entries = append(entries, rows...)
	}
	return entries, complete
}

// historyConserved checks independent axes; a saturated total or asymmetric
// projection is not an exact durable delta source. No clamped/fabricated bytes.
func historyConserved(entries []rankingLine) bool {
	var sums [3]counts
	for _, row := range entries {
		i := 0
		switch row.Dimension {
		case "app":
		case "site":
			i = 1
		case "node":
			i = 2
		default:
			return false
		}
		if row.Upload < 0 || row.Download < 0 || (row.Upload == 0 && row.Download == 0) ||
			math.MaxInt64-sums[i].Upload < row.Upload || math.MaxInt64-sums[i].Download < row.Download {
			return false
		}
		sums[i].Upload += row.Upload
		sums[i].Download += row.Download
	}
	return sums[0] == sums[1] && sums[0] == sums[2]
}

// rankingHistorySnapshot is an unregistered candidate for an internal
// history sampler. No file, timer, socket or external request is started.
// A new loaded session has a different serial within the same process.
// Both timestamps are wall-clock diagnostics; never infer exact transfer
// times from them (counter traversal is not an atomic traffic time slice).
func rankingHistorySnapshot(s *rankingSession, requireConservation bool) string {
	if s == nil || s.serial == 0 {
		return ""
	}
	sample, sequence, at := s.snapshotWithSequence()
	raw := encodeRankingHistory(s, sample, sequence, at.UnixMilli(), requireConservation)
	if len(raw) == 0 || rankings.current.Load() != s {
		return ""
	}
	return string(raw)
}

func encodeRankingHistory(s *rankingSession, sample totals, sequence uint64, sampledAt int64, requireConservation bool) []byte {
	if sequence == 0 {
		return nil
	}
	entries, complete := historyLines(sample)
	if requireConservation && !historyConserved(entries) {
		return nil
	}
	raw, err := json.Marshal(rankingHistoryEnvelope{
		Scope: "session-history-v1", Serial: strconv.FormatUint(s.serial, 10),
		Sequence: strconv.FormatUint(sequence, 10), StartedAtEpochMs: s.since.UnixMilli(),
		SampledAtEpochMs: sampledAt, Complete: complete, Entries: entries,
	})
	if err != nil || len(raw) > activeByteLimit {
		return nil
	}
	return raw
}

// Both projections are independent encodings of the same actual bounded
// cumulative snapshot. An unavailable history part never impersonates an
// empty baseline or changes the ordinary top20 display. Size overflow drops
// only the history part; no second tracker traversal is performed.
func rankingCombinedSnapshot(s *rankingSession) string {
	if s == nil || s.serial == 0 {
		return ""
	}
	sample, sequence, at := s.snapshotWithSequence()
	display := encodeRankingDisplay(sample)
	if len(display) == 0 {
		return ""
	}
	history := encodeRankingHistory(s, sample, sequence, at.UnixMilli(), true)
	envelope := struct {
		Scope   string          `json:"scope"`
		Display json.RawMessage `json:"display"`
		History json.RawMessage `json:"history"`
	}{"session-history-and-display-v1", display, history}
	raw, err := json.Marshal(envelope)
	if err == nil && len(raw) > activeByteLimit && len(history) > 0 {
		envelope.History = nil
		raw, err = json.Marshal(envelope)
	}
	if err != nil || len(raw) > activeByteLimit || rankings.current.Load() != s {
		return ""
	}
	return string(raw)
}
