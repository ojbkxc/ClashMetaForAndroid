package config

import (
	"testing"
	"time"

	"github.com/metacubex/mihomo/config"
	MT "github.com/metacubex/mihomo/tunnel"
)

func TestValidationWaitsForLiveConfigTransaction(t *testing.T) {
	raw, err := config.UnmarshalRawConfig([]byte("mode: global\nipv6: false\n"))
	if err != nil {
		t.Fatal(err)
	}
	oldMode := MT.Mode()
	defer MT.SetMode(oldMode)
	MT.SetMode(MT.Direct)

	// Simulate a load that owns the transaction until it installs its new
	// settings. Validation must snapshot the newly installed state, not the
	// old mode from before the transaction.
	profileLoadLock.Lock()
	started := make(chan struct{})
	done := make(chan error, 1)
	go func() {
		close(started)
		done <- validateUnappliedConfig(raw)
	}()
	<-started
	select {
	case err := <-done:
		profileLoadLock.Unlock()
		t.Fatalf("validation bypassed live config lock: %v", err)
	case <-time.After(50 * time.Millisecond):
	}
	MT.SetMode(MT.Rule)
	profileLoadLock.Unlock()
	select {
	case err := <-done:
		if err != nil {
			t.Fatal(err)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("validation did not resume after load")
	}
	if MT.Mode() != MT.Rule {
		t.Fatal("validation restored obsolete mode instead of installed mode")
	}

	// A parser failure still rolls back its temporary general settings and
	// releases the lock; later loads must not be blocked forever. Use an
	// invalid reference rather than a rule that requires fetching geodata.
	invalid, err := config.UnmarshalRawConfig([]byte("mode: global\nipv6: false\nrules:\n  - MATCH,missing-proxy\n"))
	if err != nil {
		t.Fatal(err)
	}
	if err := validateUnappliedConfig(invalid); err == nil {
		t.Fatal("invalid route accepted")
	}
	if MT.Mode() != MT.Rule {
		t.Fatal("failed validation changed installed mode")
	}
	if !profileLoadLock.TryLock() {
		t.Fatal("validation failure retained the config lock")
	}
	profileLoadLock.Unlock()
}
