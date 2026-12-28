package logging

import (
	"fmt"
	"strings"
	"testing"
	"time"
)

func transportRows(count int) []string {
	var rows []string
	for _, protocol := range []string{"anytls", "hy2", "vless"} {
		for _, phase := range []string{"tcp_setup", "udp_setup"} {
			for _, result := range []string{"handoff", "reopen_failed", "cancelled", "timeout", "certificate", "dns", "reset", "refused", "unreachable", "closed", "eof", "unknown", "ok", "tls_alert"} {
				rows = append(rows, fmt.Sprintf("[APP] NETDIAG v1 kind=transport protocol=%s phase=%s result=%s count=%d elapsed_ms=5", protocol, phase, result, count))
			}
		}
		rows = append(rows, fmt.Sprintf("[APP] NETDIAG v1 kind=transport protocol=%s phase=coverage result=wrapped_static count=%d elapsed_ms=0", protocol, count))
	}
	return rows
}

func TestCaptureShortFirstSnapshotDrainsBothSources(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	for i := 0; i < maxNetworkDiagnostics+5; i++ {
		networkDiagnostics.append(NetworkDiagnostic{
			fmt.Sprintf("[APP] NETDIAG v1 kind=direct protocol=anytls phase=probe result=ok count=%d elapsed_ms=1", i),
			int64(i),
		})
	}
	now := time.UnixMilli(1000)
	var c CaptureDiagnostics
	c.NoteRawDrop(0)
	c.NoteRawDrop(0)
	transport := transportRows(1)
	reads := 0
	var accepted []NetworkDiagnostic
	for tick := 0; tick < 8; tick++ {
		burst := 0
		if !c.Pump(0, now.Add(time.Duration(tick)*CaptureDiagnosticInterval), func() []string {
			reads++
			return transport
		}, func(row NetworkDiagnostic) int {
			burst++
			if burst > 32 {
				t.Fatal("burst exceeded Android callback channel capacity")
			}
			accepted = append(accepted, row)
			return captureAccepted
		}) {
			t.Fatal("capture closed")
		}
	}
	if reads != 1 || len(accepted) != maxNetworkDiagnostics+len(transport)+2 {
		t.Fatalf("short capture incomplete: snapshot reads=%d accepted=%d", reads, len(accepted))
	}
	var seenQueue, seenCallback int
	for _, row := range accepted {
		if strings.Contains(row.Message, "phase=queue result=dropped count=5 ") {
			seenQueue++
		}
		if strings.Contains(row.Message, "phase=callback result=dropped count=2 ") {
			seenCallback++
		}
		if strings.Contains(row.Message, "kind=transport ") && row.TimeMillis != now.UnixMilli() {
			t.Fatal("transport snapshot timestamp changed during drain")
		}
	}
	if seenQueue != 1 || seenCallback != 1 {
		t.Fatal("queue/callback loss markers not distinguished")
	}
}

func TestCaptureFullChannelRetriesBothSourcesFairly(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	const queued = "[APP] NETDIAG v1 kind=health protocol=vless phase=website_dial result=timeout count=1 elapsed_ms=20"
	networkDiagnostics.append(NetworkDiagnostic{queued, 4})
	networkDiagnostics.append(NetworkDiagnostic{queued, 5})
	var c CaptureDiagnostics
	start := time.UnixMilli(1000)
	row := transportRows(1)[0]
	snapshot := func() []string { return []string{row} }
	var accepted []NetworkDiagnostic
	for tick := 0; tick < 4; tick++ {
		sent := 0
		if !c.Pump(0, start.Add(time.Duration(tick)*CaptureDiagnosticInterval), snapshot, func(r NetworkDiagnostic) int {
			if sent == 1 { return captureFull }
			sent++
			accepted = append(accepted, r)
			return captureAccepted
		}) {
			t.Fatal("full callback stopped capture")
		}
	}
	if len(accepted) != 3 || accepted[0].TimeMillis != 4 ||
		accepted[1].Message != row || accepted[2].TimeMillis != 5 {
		t.Fatalf("backpressure lost or starved records: %v", accepted)
	}
}

func TestCaptureClearDiscardsOldSnapshotAndRejectedQueueMarker(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	var c CaptureDiagnostics
	now := time.UnixMilli(1000)
	old := transportRows(1)
	var accepted []string
	collect := func(r NetworkDiagnostic) int {
		accepted = append(accepted, r.Message)
		return captureAccepted
	}
	if !c.Pump(0, now, func() []string { return old }, collect) || len(accepted) != captureTransportBurst {
		t.Fatal("initial snapshot did not leave pending rows")
	}
	c.NoteRawDrop(0)
	ClearNetworkDiagnostics()
	accepted = nil
	newRow := "[APP] NETDIAG v1 kind=transport protocol=vless phase=coverage result=wrapped_static count=0 elapsed_ms=0"
	c.Pump(1, now.Add(CaptureDiagnosticInterval), func() []string { return []string{newRow} }, collect)
	if len(accepted) != 1 || accepted[0] != newRow {
		t.Fatal("old transport or callback drop marker reappeared after clear")
	}
	if c.Pump(1, now.Add(captureSnapshotRefresh+time.Second), func() []string { return []string{newRow+" PRIVATE", old[0]} }, func(r NetworkDiagnostic) int {
		if r.Message != old[0] { t.Fatal("unexpected snapshot row", r) }
		return captureClosed
	}) {
		t.Fatal("closed callback should stop capture")
	}
}

func TestCaptureSnapshotRefreshOnlySendsChanges(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	var c CaptureDiagnostics
	start := time.UnixMilli(1000)
	rows := transportRows(1)[:2]
	collect := func(r NetworkDiagnostic) int { return captureAccepted }
	c.Pump(0, start, func() []string { return rows }, collect)
	reads := 0
	var result []NetworkDiagnostic
	snapshot := func() []string {
		reads++
		return []string{rows[0], transportRows(2)[1]}
	}
	for _, offset := range []time.Duration{time.Second, 4*time.Second, 5*time.Second} {
		c.Pump(0, start.Add(offset), snapshot, func(r NetworkDiagnostic) int {
			result = append(result,r)
			return captureAccepted
		})
	}
	if reads != 1 || len(result) != 1 || !strings.Contains(result[0].Message, "count=2 ") ||
		result[0].TimeMillis != start.Add(5*time.Second).UnixMilli() {
		t.Fatal("unexpected refresh", reads,result)
	}
}

func TestCaptureRawDropMarkerRetriedUntilAccepted(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	var c CaptureDiagnostics
	c.NoteRawDrop(0)
	c.NoteRawDrop(0)
	snapshot := func() []string { return nil }
	now := time.UnixMilli(1)
	if !c.Pump(0, now, snapshot, func(r NetworkDiagnostic) int { return captureFull }) {
		t.Fatal("full callback should not close")
	}
	c.NoteRawDrop(0)
	c.Pump(0, now.Add(time.Second), snapshot, func(r NetworkDiagnostic) int {
		if !strings.Contains(r.Message, "phase=callback result=dropped count=3 ") { t.Fatal("lost marker count", r) }
		return captureAccepted
	})
	if c.rawDropped != 0 {
		t.Fatal("accepted marker did not clear its count")
	}
}

func TestCaptureRawLossDoesNotStarveStructuredSources(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	const queued = "[APP] NETDIAG v1 kind=health protocol=vless phase=website_dial result=timeout count=1 elapsed_ms=20"
	networkDiagnostics.append(NetworkDiagnostic{queued, 4})
	networkDiagnostics.append(NetworkDiagnostic{queued, 5})
	var c CaptureDiagnostics
	row := transportRows(1)[0]
	snapshot := func() []string { return []string{row} }
	var accepted []string
	now := time.UnixMilli(1000)
	for tick := 0; tick < 4; tick++ {
		// Continuous ordinary-message rejection must not consume the
		// sole remaining callback slot at every diagnostics tick.
		c.NoteRawDrop(0)
		sent := 0
		c.Pump(0, now.Add(time.Duration(tick)*CaptureDiagnosticInterval), snapshot, func(r NetworkDiagnostic) int {
			if sent == 1 { return captureFull }
			sent++
			accepted = append(accepted, r.Message)
			return captureAccepted
		})
	}
	if len(accepted) != 4 || accepted[0] != queued || accepted[1] != row ||
		!strings.Contains(accepted[2], "phase=callback result=dropped count=3 ") || accepted[3] != queued {
		t.Fatal("a source starved while callback repeatedly filled", accepted)
	}
}
