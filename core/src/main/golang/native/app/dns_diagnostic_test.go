package app

import (
	"strings"
	"testing"
	"time"
)

func TestDNSDiagnosticFixedSchema(t *testing.T) {
	for _, tc := range []struct {
		operation dnsOperation
		count     int
		want      string
	}{
		{dnsSystemUpdate, 0, "[APP] NETDIAG v1 kind=dns protocol=all phase=system_update result=returned count=0 elapsed_ms=12"},
		{dnsSystemUpdate, 2, "[APP] NETDIAG v1 kind=dns protocol=all phase=system_update result=returned count=2 elapsed_ms=12"},
		{dnsResetDispatch, 1, "[APP] NETDIAG v1 kind=dns protocol=all phase=reset result=dispatched count=1 elapsed_ms=12"},
	} {
		if got := tc.operation.diagnostic(tc.count, 12*time.Millisecond); got != tc.want {
			t.Fatalf("got %q, want %q", got, tc.want)
		}
	}
}

func TestDNSDiagnosticOnlyAfterCallbackReturn(t *testing.T) {
	returned := false
	published := 0
	observeDNSOperation(dnsResetDispatch, 1, func() {
		if published != 0 {
			t.Fatal("premature reset receipt")
		}
		returned = true
	}, func(record string) {
		if !returned || !strings.Contains(record, "result=dispatched") {
			t.Fatalf("incorrect dispatch receipt: %s", record)
		}
		published++
	})
	if published != 1 {
		t.Fatalf("expected one receipt, got %d", published)
	}
}

func TestDNSDiagnosticDoesNotReportReturnOnPanic(t *testing.T) {
	defer func() {
		if recover() == nil {
			t.Fatal("unexpected swallowed panic")
		}
	}()
	observeDNSOperation(dnsSystemUpdate, 0, func() { panic("synthetic") }, func(string) {
		t.Fatal("reported returned operation despite panic")
	})
}
