package logging

import (
	"fmt"
	"regexp"
	"strings"
	"sync"
	"time"
)

// Network diagnostic rows contain only fixed labels and bounded integers.
// Keep them separately from raw connection logs, including before the user
// opens the diagnostic page. The queue lives only in this core process.
const maxNetworkDiagnostics = 128

type NetworkDiagnostic struct {
	Message string
	TimeMillis int64
}

var networkDiagnosticLine = regexp.MustCompile(
	`^\[APP\] NETDIAG v1 kind=(direct|health|dns) protocol=(anytls|hy2|vless|other|all) phase=(batch|probe|dns|tcp|quic|tls|website|system_update|reset) result=(complete|busy|recent|unavailable_or_changed|unknown|candidates|eligible|planned|attempted|discarded|timeout|canceled|ok|reset|refused|unreachable|protection|unsupported|no_rtt|error|providers|sampled|failed|returned|dispatched) count=[0-9]{1,6} elapsed_ms=[0-9]{1,6}$`)

// Terminal URLTest rows are narrower than historical batch observations:
// only protocol kinds, fixed phases/results, and one observed test outcome.
// In particular, never accept a status number, host, URL or error string
// supplied as a phase or outcome label.
var websiteDiagnosticLine = regexp.MustCompile(
	`^\[APP\] NETDIAG v1 kind=health protocol=(anytls|hy2|vless|other) phase=((website_dial|website_prepare|website_request) result=(timeout|canceled|certificate|reset|refused|unreachable|eof|error|dns|dns_timeout|dns_no_address|ip_policy|quic_reset|quic_transport|tls_alert|reality_auth)|website_response result=(ok|status_mismatch|error)) count=1 elapsed_ms=[0-9]{1,6}$`)

// V2 rows carry only opaque hexadecimal receipt IDs. The node must be
// nonzero, and direct tests must be assigned to a known batch. Only existing
// direct phase/outcome pairs are accepted.
var nodeDiagnosticLine = regexp.MustCompile(
	`^\[APP\] NETDIAG v2 kind=(direct|health) protocol=(anytls|hy2|vless|other) phase=([a-z_]{1,16}) result=([a-z_]{1,16}) count=1 elapsed_ms=([0-9]{1,6}) node=([0-9a-f]{16}) batch=([0-9a-f]{16})$`)
var directNodeDiagnosticPhase = regexp.MustCompile(
	`^(probe (unknown|ok|timeout|reset|refused|unreachable|canceled|protection|unsupported|no_rtt)|dns (error|timeout)|(tls|quic|tcp) error)$`)

const unknownDiagnosticID = "0000000000000000"

func validNodeDiagnostic(message string) bool {
	m := nodeDiagnosticLine.FindStringSubmatch(message)
	if m == nil || m[6] == unknownDiagnosticID {
		return false
	}
	if m[1] == "direct" {
		return m[7] != unknownDiagnosticID && directNodeDiagnosticPhase.MatchString(m[3]+" "+m[4])
	}
	// Reuse the terminal allowlist instead of creating a separate, more
	// permissive result vocabulary when adding correlation fields.
	legacy := strings.Replace(message[:strings.Index(message, " node=")], "NETDIAG v2", "NETDIAG v1", 1)
	return websiteDiagnosticLine.MatchString(legacy)
}

func validNetworkDiagnostic(message string) bool {
	return networkDiagnosticLine.MatchString(message) || websiteDiagnosticLine.MatchString(message) || validNodeDiagnostic(message)
}

// RecordNodeDiagnostic accepts only fixed stage/outcome labels and numeric
// opaque identifiers. The capture queue revalidates the complete row.
func RecordNodeDiagnostic(kind, protocol, phase, result string, elapsedMillis int64, node, batch uint64) {
	if node == 0 || (kind == "direct" && batch == 0) {
		return
	}
	if elapsedMillis < 0 {
		elapsedMillis = 0
	} else if elapsedMillis > 999999 {
		elapsedMillis = 999999
	}
	RecordNetworkDiagnostic(fmt.Sprintf("[APP] NETDIAG v2 kind=%s protocol=%s phase=%s result=%s count=1 elapsed_ms=%d node=%016x batch=%016x",
		kind, protocol, phase, result, elapsedMillis, node, batch))
}

type diagnosticQueue struct {
	mu sync.Mutex
	rows []NetworkDiagnostic
	dropped int
}

var networkDiagnostics diagnosticQueue

func (q *diagnosticQueue) append(row NetworkDiagnostic) {
	if !validNetworkDiagnostic(row.Message) || row.TimeMillis < 0 {
		return
	}
	q.mu.Lock()
	defer q.mu.Unlock()
	if len(q.rows) == maxNetworkDiagnostics {
		copy(q.rows, q.rows[1:])
		q.rows[len(q.rows)-1] = row
		if q.dropped < 999999 { q.dropped++ }
		return
	}
	q.rows = append(q.rows, row)
}

func RecordNetworkDiagnostic(line string) {
	networkDiagnostics.append(NetworkDiagnostic{line, time.Now().UnixMilli()})
}

// DrainNetworkDiagnostics is used only during an explicit diagnostic capture.
// The caller serializes drain/requeue with clear; producers never wait for
// Android callbacks while holding the queue mutex.
func DrainNetworkDiagnostics(limit int) ([]NetworkDiagnostic, int) {
	q := &networkDiagnostics
	q.mu.Lock()
	defer q.mu.Unlock()
	if limit < 0 { limit = 0 }
	if limit > len(q.rows) { limit = len(q.rows) }
	rows := append([]NetworkDiagnostic(nil), q.rows[:limit]...)
	copy(q.rows, q.rows[limit:])
	for i := len(q.rows)-limit; i < len(q.rows); i++ {
		q.rows[i] = NetworkDiagnostic{}
	}
	q.rows = q.rows[:len(q.rows)-limit]
	dropped := q.dropped
	q.dropped = 0
	return rows, dropped
}

func RequeueNetworkDiagnostics(rows []NetworkDiagnostic, dropped int) {
	q := &networkDiagnostics
	q.mu.Lock()
	defer q.mu.Unlock()
	if dropped > 0 {
		q.dropped += dropped
		if q.dropped > 999999 { q.dropped = 999999 }
	}
	if len(rows) == 0 { return }
	ordered := append(append([]NetworkDiagnostic(nil), rows...), q.rows...)
	if extra := len(ordered)-maxNetworkDiagnostics; extra > 0 {
		q.dropped += extra
		if q.dropped > 999999 { q.dropped = 999999 }
		ordered = ordered[extra:]
	}
	q.rows = ordered
}

func ClearNetworkDiagnostics() {
	q := &networkDiagnostics
	q.mu.Lock()
	defer q.mu.Unlock()
	q.rows = nil
	q.dropped = 0
}
