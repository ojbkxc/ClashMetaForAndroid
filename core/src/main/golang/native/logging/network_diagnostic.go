package logging

import (
	"regexp"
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
	`^\[APP\] NETDIAG v1 kind=health protocol=(anytls|hy2|vless|other) phase=((website_dial|website_prepare|website_request) result=(timeout|canceled|certificate|reset|refused|unreachable|eof|error|dns|dns_timeout|dns_no_address|ip_policy|quic_reset|quic_transport|tls_alert)|website_response result=(ok|status_mismatch|error)) count=1 elapsed_ms=[0-9]{1,6}$`)

func validNetworkDiagnostic(message string) bool {
	return networkDiagnosticLine.MatchString(message) || websiteDiagnosticLine.MatchString(message)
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
