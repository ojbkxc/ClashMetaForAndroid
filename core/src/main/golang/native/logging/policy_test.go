package logging

import (
	"testing"

	"github.com/metacubex/mihomo/log"
)

func TestConfiguredLogLevelAndAppDiagnostics(t *testing.T) {
	tests := []struct {
		level, configured log.LogLevel
		payload string
		want bool
	}{
		{log.DEBUG, log.INFO, "verbose dial", false},
		{log.DEBUG, log.DEBUG, "verbose dial", true},
		{log.INFO, log.INFO, "connection", true},
		{log.WARNING, log.INFO, "warning", true},
		{log.ERROR, log.WARNING, "failure", true},
		{log.INFO, log.SILENT, "connection", false},
		{log.DEBUG, log.SILENT, "[APP] diagnostic", true},
		{log.LogLevel(999), log.INFO, "[APP] unknown", false},
	}
	for _, tc := range tests {
		if got := ShouldForward(tc.level, tc.configured, tc.payload); got != tc.want {
			t.Errorf("level=%v configured=%v got=%v want=%v", tc.level, tc.configured, got, tc.want)
		}
	}
}
