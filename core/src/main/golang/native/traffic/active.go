// Package traffic serves the local, read-only active connection ranking.
// Finished connections are not retained; this is not a historical ledger.
package traffic

import (
	"bytes"
	"encoding/json"
	"math"
	"net/netip"
	"strings"
	"unicode"
	"unicode/utf8"

	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/constant/features"
	"github.com/metacubex/mihomo/tunnel/statistic"
)

const (
	activeRowLimit  = 4096
	activeByteLimit = 2 << 20
)

type activeEntry struct {
	Application string `json:"application"`
	UID         *int32 `json:"uid,omitempty"`
	Host        string `json:"host"`
	Node        string `json:"node"`
	Upload      int64  `json:"upload"`
	Download    int64  `json:"download"`
}

// ActiveSnapshot uses exactly the tracker fields underlying Manager.Snapshot,
// but stops Manager.Range at the cap instead of materializing every live
// connection in an unbounded slice. No history, IP source or rule payload
// crosses JNI. A partial observation must not be presented as a complete top.
func ActiveSnapshot() string {
	return encodeActiveSnapshot(func(visit func(*statistic.TrackerInfo) bool) {
		statistic.DefaultManager.Range(func(t statistic.Tracker) bool {
			return visit(t.Info())
		})
	}, features.CMFA, activeRowLimit, activeByteLimit)
}

func encodeActiveSnapshot(rangeInfo func(func(*statistic.TrackerInfo) bool), androidResolver bool, limit, maxBytes int) string {
	var entries bytes.Buffer
	complete := true
	visited := 0
	rangeInfo(func(info *statistic.TrackerInfo) bool {
		if visited >= limit {
			complete = false
			return false
		}
		visited++
		row, ok := entryFromTracker(info, androidResolver)
		if !ok {
			complete = false
			return true
		}
		raw, err := json.Marshal(row)
		if err != nil {
			complete = false
			return true
		}
		// Reserve space for the envelope and a separator. A bounded local
		// result can be aggregated in Kotlin without exposing raw rows to IPC.
		if entries.Len()+len(raw)+128 > maxBytes {
			complete = false
			return false
		}
		if entries.Len() > 0 {
			entries.WriteByte(',')
		}
		entries.Write(raw)
		return true
	})
	flag := "true"
	if !complete {
		flag = "false"
	}
	return `{"scope":"active","complete":` + flag + `,"entries":[` + entries.String() + `]}`
}

func entryFromTracker(info *statistic.TrackerInfo, androidResolver bool) (activeEntry, bool) {
	if info == nil {
		return activeEntry{}, false
	}
	out := activeEntry{Upload: info.UploadTotal.Load(), Download: info.DownloadTotal.Load()}
	if out.Upload < 0 || out.Download < 0 {
		return activeEntry{}, false
	}
	// Chain.Last() returns index zero, the leaf actually used by this
	// connection (not the selector's current choice or all the hop names).
	out.Node = boundedNodeName(info.Chain.Last())
	if m := info.Metadata; m != nil {
		out.Host = safeDestination(m)
		// On the CMFA build, Process is populated only by its Android
		// package resolver or by the internal listener. The resolver can
		// return a shared-UID label; Kotlin must independently validate
		// the candidate against PackageManager before attribution.
		if m.Type != C.INNER {
			if androidResolver && packageCandidate(m.Process) {
				out.Application = m.Process
			}
			if m.Uid > 0 && m.Uid <= math.MaxInt32 {
				uid := int32(m.Uid)
				out.UID = &uid
			}
		}
	}
	return out, true
}

func boundedNodeName(value string) string {
	if len(value) > 512 || !utf8.ValidString(value) || utf8.RuneCountInString(value) > 128 {
		return ""
	}
	for _, r := range value {
		if unicode.IsControl(r) {
			return ""
		}
	}
	return value
}

func packageCandidate(value string) bool {
	if value == "" || len(value) > 128 {
		return false
	}
	for _, part := range strings.Split(value, ".") {
		if len(part) == 0 {
			return false
		}
		for i := 0; i < len(part); i++ {
			c := part[i]
			if !(c >= 'A' && c <= 'Z' || c >= 'a' && c <= 'z' || c == '_' || i > 0 && c >= '0' && c <= '9') {
				return false
			}
		}
	}
	return true
}

func safeDestination(m *C.Metadata) string {
	if hostname := boundedHost(m.Host); hostname != "" {
		return hostname
	}
	if hostname := boundedHost(m.SniffHost); hostname != "" {
		return hostname
	}
	// Fake-IP addresses are synthetic DNS mappings, not website identities.
	// Keep a validated host above when available, otherwise retain unknown.
	if m.DNSMode == C.DNSFakeIP {
		return ""
	}
	if m.DstIP.IsValid() && m.DstIP.Zone() == "" {
		return m.DstIP.Unmap().String()
	}
	return ""
}

func boundedHost(value string) string {
	// Accept only DNS labels or literal IPs; never return URLs, credentials,
	// paths, ports, interface names, or arbitrary sniffed text.
	if value == "" || len(value) > 254 {
		return ""
	}
	if ip, err := netip.ParseAddr(value); err == nil {
		if ip.Zone() != "" {
			return ""
		}
		return ip.Unmap().String()
	}
	value = strings.TrimSuffix(value, ".")
	if len(value) == 0 || len(value) > 253 {
		return ""
	}
	for _, label := range strings.Split(value, ".") {
		if len(label) == 0 || len(label) > 63 || label[0] == '-' || label[len(label)-1] == '-' {
			return ""
		}
		for i := 0; i < len(label); i++ {
			c := label[i]
			if !(c >= 'A' && c <= 'Z' || c >= 'a' && c <= 'z' || c >= '0' && c <= '9' || c == '-') {
				return ""
			}
		}
	}
	return strings.ToLower(value)
}
