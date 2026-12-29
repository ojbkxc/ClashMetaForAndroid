// Read-only, process-local details of connections observed in the live tracker.
// Unlike the ranking receipt, this retains the actual tracker UUID, matched
// rule and complete engine-reported chain, with explicit omissions for unknown
// or unsafe fields. The owning service must establish ready/profile/generation
// and monotonic capture time before exposing a page. Never log these details.
package traffic

import (
	"bytes"
	"encoding/json"
	"math"
	"net/netip"
	"strconv"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/gofrs/uuid/v5"
	C "github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/constant/features"
	"github.com/metacubex/mihomo/tunnel/statistic"
)

const (
	connectionRowLimit   = 4096
	connectionByteLimit  = 8 << 20
	connectionChainLimit = 8
)

type connectionDestination struct {
	Kind  string `json:"kind"`
	Value string `json:"value"`
}

type connectionRule struct {
	Type    string `json:"type"`
	Payload string `json:"payload,omitempty"`
}

type connectionChain struct {
	Order string   `json:"order"`
	Hops  []string `json:"hops"`
}

type connectionEntry struct {
	ID          string                 `json:"id"`
	Application string                 `json:"application,omitempty"`
	UID         *int32                 `json:"uid,omitempty"`
	Destination *connectionDestination `json:"destination,omitempty"`
	MatchedRule *connectionRule        `json:"matchedRule,omitempty"`
	Chain       *connectionChain       `json:"chain,omitempty"`
	Upload      *int64                 `json:"upload,omitempty"`
	Download    *int64                 `json:"download,omitempty"`
}

type connectionEnvelope struct {
	Scope            string            `json:"scope"`
	Complete         bool              `json:"complete"`
	SampledAtEpochMs int64             `json:"sampledAtEpochMs"`
	Entries          []connectionEntry `json:"entries"`
}

// ConnectionSnapshot materializes no unbounded Manager.Snapshot. It visits
// at most cap+1 current trackers, copies only the bounded display projection,
// never resolves DNS, closes sockets, changes configuration, or retains history.
func ConnectionSnapshot() string {
	return encodeConnectionSnapshot(func(visit func(string, *statistic.TrackerInfo) bool) {
		statistic.DefaultManager.Range(func(t statistic.Tracker) bool {
			return visit(t.ID(), t.Info())
		})
	}, features.CMFA, connectionRowLimit, connectionByteLimit)
}

func encodeConnectionSnapshot(
	rangeInfo func(func(string, *statistic.TrackerInfo) bool),
	androidResolver bool, limit, maxBytes int,
) string {
	// Wall-clock capture start is informational only. Counters are sampled
	// during the traversal; this is not an atomic whole-manager snapshot.
	sampledAt := time.Now().UnixMilli()
	var entries bytes.Buffer
	seen := make(map[string]struct{})
	complete := true
	visited := 0
	rangeInfo(func(id string, info *statistic.TrackerInfo) bool {
		if visited >= limit {
			complete = false
			return false
		}
		visited++
		row, ok := connectionFromTracker(id, info, androidResolver)
		if !ok {
			complete = false
			return true
		}
		if _, duplicate := seen[row.ID]; duplicate {
			complete = false
			return true
		}
		seen[row.ID] = struct{}{}
		raw, err := json.Marshal(row)
		if err != nil {
			complete = false
			return true
		}
		// Constant bounded envelope + separator. Never emit a partial row.
		if entries.Len()+len(raw)+160 > maxBytes {
			complete = false
			return false
		}
		if entries.Len() > 0 {
			entries.WriteByte(',')
		}
		entries.Write(raw)
		return true
	})
	flag := strconv.FormatBool(complete)
	return `{"scope":"active","complete":` + flag + `,"sampledAtEpochMs":` +
		strconv.FormatInt(sampledAt, 10) + `,"entries":[` + entries.String() + "]}"
}

func connectionFromTracker(id string, info *statistic.TrackerInfo, androidResolver bool) (connectionEntry, bool) {
	if info == nil || info.UUID == uuid.Nil || id != info.UUID.String() {
		return connectionEntry{}, false
	}
	row := connectionEntry{ID: id}
	upload, download := info.UploadTotal.Load(), info.DownloadTotal.Load()
	// Do not synthesize zero to repair a missing/overflowed counter pair.
	if upload >= 0 && download >= 0 {
		row.Upload, row.Download = &upload, &download
	}
	row.Chain = actualConnectionChain(info.Chain)
	row.MatchedRule = actualConnectionRule(info.Rule, info.RulePayload)
	if m := info.Metadata; m != nil {
		row.Destination = actualConnectionDestination(m)
		// Only a CMFA Android resolver candidate may be emitted. The service
		// must verify the exact unique installed package; shared UID labels
		// are not reliable identity. Internal listener names are not apps.
		if androidResolver && m.Type != C.INNER && packageCandidate(m.Process) {
			row.Application = m.Process
			if m.Uid > 0 && m.Uid <= math.MaxInt32 {
				uid := int32(m.Uid)
				row.UID = &uid
			}
		}
	}
	return row, true
}

func actualConnectionDestination(m *C.Metadata) *connectionDestination {
	for _, host := range []string{m.Host, m.SniffHost} {
		value := boundedHost(host)
		if value == "" {
			continue
		}
		if ip, err := netip.ParseAddr(value); err == nil {
			// Fake-IP is not evidence of an actual destination address.
			if m.DNSMode != C.DNSFakeIP {
				return actualIP(ip)
			}
			continue
		}
		return &connectionDestination{Kind: "DOMAIN", Value: value}
	}
	if m.DNSMode != C.DNSFakeIP {
		return actualIP(m.DstIP)
	}
	return nil
}

func actualIP(ip netip.Addr) *connectionDestination {
	if !ip.IsValid() || ip.Zone() != "" {
		return nil
	}
	ip = ip.Unmap()
	if ip.Is4() {
		return &connectionDestination{Kind: "IPV4", Value: ip.String()}
	}
	if ip.Is6() {
		return &connectionDestination{Kind: "IPV6", Value: ip.String()}
	}
	return nil
}

func actualConnectionChain(chain C.Chain) *connectionChain {
	// Upstream Chain.Last() is index zero. Preserve every original hop and
	// its LEAF_FIRST order. If any part is not safe, omit the whole chain
	// rather than present a truncated or substitute leaf as "the chain".
	if len(chain) == 0 || len(chain) > connectionChainLimit {
		return nil
	}
	hops := make([]string, len(chain))
	for i, name := range chain {
		if !safeConnectionLabel(name) {
			return nil
		}
		hops[i] = name
	}
	return &connectionChain{Order: "LEAF_FIRST", Hops: hops}
}

func safeConnectionLabel(v string) bool {
	if len(v) == 0 || len(v) > 512 || !utf8.ValidString(v) ||
		strings.TrimSpace(v) == "" || strings.ContainsAny(v, "/\\@?=#") {
		return false
	}
	units := 0
	for _, r := range v {
		if unicode.IsControl(r) || unicode.Is(unicode.Cf, r) {
			return false
		}
		units++
		if r > 0xffff {
			units++
		}
		if units > 128 {
			return false
		}
	}
	return true
}

func actualConnectionRule(kind, payload string) *connectionRule {
	// Exact finite RuleType.String() names from the pinned upstream tracker;
	// never return arbitrary expressions or synthetic rules derived from mode.
	switch kind {
	case "Domain", "DomainSuffix", "DomainKeyword", "DomainRegex", "DomainWildcard",
		"GeoSite", "GeoIP", "SrcGeoIP", "IPASN", "SrcIPASN", "IPCIDR", "SrcIPCIDR",
		"IPSuffix", "SrcIPSuffix", "SrcPort", "DstPort", "InPort", "InUser", "InName",
		"InType", "ProcessName", "ProcessPath", "ProcessNameRegex", "ProcessPathRegex",
		"ProcessNameWildcard", "ProcessPathWildcard", "RematchName", "Match", "RuleSet",
		"Network", "DSCP", "Uid", "SubRules", "AND", "OR", "NOT":
		rule := &connectionRule{Type: kind}
		// Domain match payload only. Regex, IP/CIDR, process paths, logical
		// expressions, labels containing credentials or other payloads are
		// deliberately omitted while retaining the actual matched rule type.
		if kind == "Domain" || kind == "DomainSuffix" {
			if value := boundedHost(payload); value != "" {
				if _, err := netip.ParseAddr(value); err != nil {
					rule.Payload = value
				}
			}
		}
		return rule
	default:
		return nil
	}
}
