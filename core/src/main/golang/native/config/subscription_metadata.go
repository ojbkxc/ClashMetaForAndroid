package config

import (
	"net/http"
	"strconv"
	"strings"
)

// Values are restricted to bounded nonnegative decimal numbers before they
// cross JNI. Unknown keys and headers never become status arguments.
type subscriptionMetadata struct {
	present bool
	userInfo string
	interval string
}

func nonnegativeHeaderNumber(raw string, fractional bool) string {
	raw = strings.TrimSpace(raw)
	whole, fraction, found := strings.Cut(raw, ".")
	if found {
		if !fractional || fraction == "" {
			return ""
		}
		for _, digit := range fraction {
			if digit < '0' || digit > '9' {
				return ""
			}
		}
	}
	if whole == "" {
		return ""
	}
	for _, digit := range whole {
		if digit < '0' || digit > '9' {
			return ""
		}
	}
	n, err := strconv.ParseInt(whole, 10, 64)
	if err != nil {
		return ""
	}
	return strconv.FormatInt(n, 10)
}

func cleanSubscriptionMetadata(headers http.Header) subscriptionMetadata {
	fields := make(map[string]string, 4)
	conflict := make(map[string]bool, 4)
	for _, header := range headers.Values("Subscription-Userinfo") {
		for _, entry := range strings.Split(header, ";") {
			key, value, exists := strings.Cut(entry, "=")
			if !exists {
				continue
			}
			key = strings.ToLower(strings.TrimSpace(key))
			switch key {
			case "upload", "download", "total", "expire":
				normalized := nonnegativeHeaderNumber(value, true)
				if normalized == "" {
					continue
				}
				if key == "expire" {
					seconds, _ := strconv.ParseInt(normalized, 10, 64)
					if seconds > (1<<63-1)/1000 {
						continue
					}
				}
				if previous, found := fields[key]; found && previous != normalized {
					conflict[key] = true
				}
				fields[key] = normalized
			}
		}
	}
	var parts []string
	for _, key := range []string{"upload", "download", "total", "expire"} {
		if value, found := fields[key]; found && !conflict[key] {
			parts = append(parts, key+"="+value)
		}
	}
	interval := ""
	intervalConflict := false
	for _, raw := range headers.Values("Profile-Update-Interval") {
		value := nonnegativeHeaderNumber(raw, false)
		if value == "" {
			continue
		}
		if interval != "" && interval != value {
			intervalConflict = true
		}
		interval = value
	}
	if intervalConflict {
		interval = ""
	}
	return subscriptionMetadata{present: len(headers.Values("Subscription-Userinfo")) > 0 ||
		len(headers.Values("Profile-Update-Interval")) > 0, userInfo: strings.Join(parts, ";"), interval: interval}
}
