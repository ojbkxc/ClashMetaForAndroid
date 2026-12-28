package app

import (
	"fmt"
	"time"
)

// These operations have no resolver status/error return. Only record the
// boundary that actually returned, not DNS query success or reset completion.
type dnsOperation uint8

const (
	dnsSystemUpdate dnsOperation = iota
	dnsResetDispatch
)

func (operation dnsOperation) diagnostic(count int, elapsed time.Duration) string {
	phase, result := "system_update", "returned"
	if operation == dnsResetDispatch {
		phase, result = "reset", "dispatched"
	}
	return fmt.Sprintf("[APP] NETDIAG v1 kind=dns protocol=all phase=%s result=%s count=%d elapsed_ms=%d",
		phase, result, count, elapsed.Milliseconds())
}

func observeDNSOperation(operation dnsOperation, count int, call func(), publish func(string)) {
	start := time.Now()
	call()
	publish(operation.diagnostic(count, time.Since(start)))
}
