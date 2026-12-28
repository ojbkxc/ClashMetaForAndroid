package logging

import (
	"fmt"
	"testing"
)

func TestFixedNetworkDiagnosticQueueBoundsReplayAndClear(t *testing.T) {
	ClearNetworkDiagnostics()
	defer ClearNetworkDiagnostics()
	for i := 0; i < maxNetworkDiagnostics+2; i++ {
		networkDiagnostics.append(NetworkDiagnostic{
			fmt.Sprintf("[APP] NETDIAG v1 kind=direct protocol=anytls phase=probe result=ok count=%d elapsed_ms=1", i),
			int64(i),
		})
	}
	networkDiagnostics.append(NetworkDiagnostic{"[APP] NETDIAG v1 kind=direct protocol=secret.invalid phase=probe result=ok count=1 elapsed_ms=2", 1})
	networkDiagnostics.append(NetworkDiagnostic{"[APP] NETDIAG v1 kind=dns protocol=all phase=reset result=dispatched count=1 elapsed_ms=2 PRIVATE", 1})
	rows, dropped := DrainNetworkDiagnostics(3)
	if dropped != 2 || len(rows) != 3 || rows[0].TimeMillis != 2 {
		t.Fatal("bounded queue accepted invalid row or lost FIFO ordering")
	}
	RequeueNetworkDiagnostics(rows[1:], dropped)
	replayed, lost := DrainNetworkDiagnostics(2)
	if lost != 2 || len(replayed) != 2 || replayed[0] != rows[1] || replayed[1] != rows[2] {
		t.Fatal("unaccepted rows not restored in order")
	}
	ClearNetworkDiagnostics()
	if rest, lost := DrainNetworkDiagnostics(128); len(rest) != 0 || lost != 0 {
		t.Fatal("cleared summaries reappeared")
	}
}
