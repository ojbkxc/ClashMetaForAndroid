// Package logging provides the common Android sink and diagnostic capture filter.
package logging

import (
	"regexp"
	"strings"

	"github.com/metacubex/mihomo/log"
)

var link = regexp.MustCompile(`[A-Za-z][A-Za-z0-9+.-]*://[^\s"<>]+`)

// Android's system log is written before the Kotlin diagnostic scrubber.
// Strip whole links (including path tokens and share credentials) at both
// native sinks. Do this after level filtering and avoid regex work on hot
// connection logs without a URI.
func AndroidMessage(payload string) string {
	if len(payload) > 16*1024 {
		return "[Oversized log message omitted]"
	}
	if !strings.Contains(payload, "://") {
		return payload
	}
	return link.ReplaceAllString(payload, "[URL]")
}

// ShouldForward avoids native copies for events excluded by the configured
// log level, while retaining the existing [APP] diagnostics at any level.
func ShouldForward(level, configured log.LogLevel, payload string) bool {
	if level < log.DEBUG || level > log.SILENT {
		return false
	}
	return level >= configured || strings.HasPrefix(payload, "[APP]")
}
