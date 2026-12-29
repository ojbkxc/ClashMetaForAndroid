package logging

import (
	"fmt"
	"regexp"
	"strings"
	"time"
)

// Capture uses a bounded burst rather than draining the entire native queue
// in one callback. A normal burst fits the 32-entry Android callback channel
// (16 queue rows, 12 transport rows, and up to two overflow markers).
// The caller only invokes Pump while the user-owned capture is active.
const (
	CaptureDiagnosticInterval = 250 * time.Millisecond
	captureQueueBurst         = 16
	captureTransportBurst     = 12
	captureSnapshotRefresh    = 5 * time.Second
	captureCountLimit         = 999999
	captureAccepted           = 0
	captureClosed             = 1
	captureFull               = 2
)

var transportDiagnosticLine = regexp.MustCompile(
	`^\[APP\] NETDIAG v1 kind=transport protocol=(anytls|hy2|vless) phase=(tcp_setup|udp_setup|quic_wait|hy_open|quic_dial|connect|tls|reuse|reopen|reality|stream) result=(handoff|reopen_failed|cancelled|timeout|certificate|dns|reset|refused|unreachable|closed|eof|unknown|ok|tls_alert|reality_auth) count=[0-9]{1,6} elapsed_ms=[0-9]{1,6}$`)
var transportCoverageLine = regexp.MustCompile(
	`^\[APP\] NETDIAG v1 kind=transport protocol=(anytls|hy2|vless) phase=coverage result=(wrapped_static|skip_verify) count=[0-9]{1,6} elapsed_ms=0$`)

// CaptureDiagnostics tracks one subscriber's delivery state. All calls are
// made by that subscriber, serialized with clear of the underlying summaries.
// Only accepted records count as delivered; a full callback is backpressure.
type CaptureDiagnostics struct {
	generation uint64
	firstSource int
	rawDropped int

	lastTransport map[string]string
	snapshot []string
	snapshotTime int64
	cursor int
	nextSnapshot time.Time
}

func (c *CaptureDiagnostics) reset(generation uint64) {
	if c.generation != generation {
		*c = CaptureDiagnostics{generation: generation}
	}
}

// NoteRawDrop counts forwarded ordinary messages rejected by the callback.
// It is a local capture coverage indicator, not a count of all lost upstream
// messages. Structured rows use the existing drain/requeue mechanism instead.
func (c *CaptureDiagnostics) NoteRawDrop(generation uint64) {
	c.reset(generation)
	if c.rawDropped < captureCountLimit {
		c.rawDropped++
	}
}

type diagnosticSender func(NetworkDiagnostic) int

func bufferDrop(phase string, count int, now time.Time) NetworkDiagnostic {
	return NetworkDiagnostic{
		Message: fmt.Sprintf("[APP] NETDIAG v1 kind=buffer protocol=all phase=%s result=dropped count=%d elapsed_ms=0", phase, count),
		TimeMillis: now.UnixMilli(),
	}
}

func (c *CaptureDiagnostics) reportRawDrop(now time.Time, send diagnosticSender) int {
	if c.rawDropped == 0 {
		return captureAccepted
	}
	status := send(bufferDrop("callback", c.rawDropped, now))
	if status == captureAccepted {
		c.rawDropped = 0
	}
	return status
}

func reportPending(now time.Time, send diagnosticSender) int {
	rows, dropped := DrainNetworkDiagnostics(captureQueueBurst)
	if dropped > 0 {
		if status := send(bufferDrop("queue", dropped, now)); status != captureAccepted {
			RequeueNetworkDiagnostics(rows, dropped)
			return status
		}
	}
	for i, row := range rows {
		if status := send(row); status != captureAccepted {
			RequeueNetworkDiagnostics(rows[i:], 0)
			return status
		}
	}
	return captureAccepted
}

func (c *CaptureDiagnostics) reportTransport(now time.Time, snapshot func() []string, send diagnosticSender) int {
	if c.snapshot == nil {
		if now.Before(c.nextSnapshot) {
			return captureAccepted
		}
		c.snapshot = snapshot()
		c.snapshotTime = now.UnixMilli()
		c.cursor = 0
		if c.lastTransport == nil {
			c.lastTransport = make(map[string]string)
		}
	}
	// Drain each frozen snapshot across the next few capture ticks. Its
	// original observation timestamp is retained even if the callback blocks.
	// Refresh only after the previous snapshot has been delivered.
	for sent := 0; c.cursor < len(c.snapshot) && sent < captureTransportBurst; {
		row := c.snapshot[c.cursor]
		if !transportDiagnosticLine.MatchString(row) && !transportCoverageLine.MatchString(row) {
			c.cursor++
			continue
		}
		key, _, _ := strings.Cut(row, " count=")
		if c.lastTransport[key] == row {
			c.cursor++
			continue
		}
		status := send(NetworkDiagnostic{Message: row, TimeMillis: c.snapshotTime})
		if status != captureAccepted {
			return status
		}
		c.lastTransport[key] = row
		c.cursor++
		sent++
	}
	if c.cursor >= len(c.snapshot) {
		c.snapshot = nil
		c.nextSnapshot = now.Add(captureSnapshotRefresh)
	}
	return captureAccepted
}

// Pump returns false when the callback closes. On each tick, rotate priority
// among the bounded queue, transport snapshots and raw loss marker so that
// even a frequently full callback cannot indefinitely favor one source.
// This scheduler does not request new probes or collect new raw traffic.
func (c *CaptureDiagnostics) Pump(generation uint64, now time.Time, snapshot func() []string, send diagnosticSender) bool {
	c.reset(generation)
	first := c.firstSource
	c.firstSource = (first + 1) % 3
	for i := 0; i < 3; i++ {
		status := captureAccepted
		switch (first + i) % 3 {
		case 0:
			status = reportPending(now, send)
		case 1:
			status = c.reportTransport(now, snapshot, send)
		case 2:
			status = c.reportRawDrop(now, send)
		}
		if status != captureAccepted {
			return status == captureFull
		}
	}
	return true
}
