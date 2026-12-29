package traffic

import (
	"strings"
	"testing"
)

func TestGoConnectionGateNeverCallsSnapshotBeforeRuntimeInit(t *testing.T) {
	var gate connectionReadGate
	calls := 0
	read := func() string { calls++; return "fixture" }
	if got, ok := gate.read(read); ok || got != "" || calls != 0 {
		t.Fatal("disabled native path queried traffic")
	}
	gate.enabled.Store(true)
	if got, ok := gate.read(read); !ok || got != "fixture" || calls != 1 {
		t.Fatal("enabled native runtime unavailable")
	}
	gate.enabled.Store(false)
	if got, ok := gate.read(read); ok || got != "" || calls != 1 {
		t.Fatal("import-only native path queried traffic")
	}
}

func TestGoConnectionGateFailureIsNotAnEmptyLiveSet(t *testing.T) {
	var gate connectionReadGate
	gate.enabled.Store(true)
	for _, read := range []func() string{
		func() string { panic("synthetic non-display data") },
		func() string { return "" },
		func() string { return strings.Repeat("x", connectionByteLimit+1) },
		func() string { gate.enabled.Store(false); return "obsolete" },
	} {
		gate.enabled.Store(true)
		if got, ok := gate.read(read); ok || got != "" {
			t.Fatal("failure represented as a live receipt")
		}
	}
}
