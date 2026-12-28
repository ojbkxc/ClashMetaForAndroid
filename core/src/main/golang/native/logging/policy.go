// Package logging provides the common Android sink and diagnostic capture filter.
package logging

import (
	"strings"

	"github.com/metacubex/mihomo/log"
)

// ShouldForward avoids native copies for events excluded by the configured
// log level, while retaining the existing [APP] diagnostics at any level.
func ShouldForward(level, configured log.LogLevel, payload string) bool {
	if level < log.DEBUG || level > log.SILENT {
		return false
	}
	return level >= configured || strings.HasPrefix(payload, "[APP]")
}
