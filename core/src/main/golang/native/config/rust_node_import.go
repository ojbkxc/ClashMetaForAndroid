package config

import (
	"encoding/json"
	"net/url"
	"strconv"
	"strings"
)

// The marker helper includes VLESS so unsupported own shares fail explicitly.
func rustLocalSharedLink(original []byte) (string, *url.URL) {
	if len(original) == 0 || len(original) > 1801 {
		return "", nil
	}
	link := strings.TrimSuffix(string(original), "\n")
	if len(link) == 0 || len(link) > 1800 || strings.ContainsAny(link, "\r\n") {
		return "", nil
	}
	u, err := url.Parse(link)
	if err != nil || u.Fragment != "Shared node" {
		return "", nil
	}
	switch u.Scheme {
	case "hysteria2", "anytls", "vless":
		return link, u
	default:
		return "", nil
	}
}

// Accept only the exact bytes of a locally exported HY2/AnyTLS share,
// after the existing pinned parser has successfully converted it. This
// routine neither parses a new protocol nor rewrites user-authored YAML.
// It removes only proven generated empty/redundant fields, and canonicalizes
// the converter's decimal port to the integer required by the Rust gate.
// Re-exporting the candidate must reproduce the original URI byte-for-byte.
// Unsupported fields/ambiguous authentication cannot be stripped.
func normalizeRustLocalSharedProfile(original, converted []byte) ([]byte, bool) {
	link, u := rustLocalSharedLink(original)
	if u == nil || u.User == nil || u.Path != "" {
		return nil, false
	}
	if _, explicitPassword := u.User.Password(); explicitPassword || u.User.Username() == "" {
		return nil, false
	}
	if u.Scheme != "hysteria2" && u.Scheme != "anytls" {
		return nil, false
	}
	// converted is only the trusted, existing converter's generated primary
	// document; do not admit any other source or infer new routing.
	var document struct {
		Proxies []map[string]any `json:"proxies"`
	}
	if json.Unmarshal(converted, &document) != nil || len(document.Proxies) != 1 {
		return nil, false
	}
	row := document.Proxies[0]
	if row["type"] != u.Scheme || row["server"] != u.Hostname() || row["password"] != u.User.Username() {
		return nil, false
	}
	port, ok := row["port"].(string)
	if !ok || port != u.Port() {
		return nil, false
	}
	n, err := strconv.Atoi(port)
	if err != nil || n < 1 || n > 65535 || strconv.Itoa(n) != port {
		return nil, false
	}
	row["port"] = n
	// The converter eagerly emits these strings even when the input has
	// no such URI parameter. Delete only an actual generated empty string.
	for _, field := range []string{"sni", "up", "down", "obfs", "obfs-password", "fingerprint"} {
		if value, exists := row[field]; exists && value == "" {
			delete(row, field)
		}
	}
	switch u.Scheme {
	case "hysteria2":
		for _, unsupported := range []string{"obfs", "obfs-password", "fingerprint"} {
			if _, exists := row[unsupported]; exists {
				return nil, false
			}
		}
	case "anytls":
		// The pinned URI parser duplicates password-only userinfo into
		// username and password. Meow only accepts password. Never drop a
		// distinct explicit username or reinterpret username:password.
		if row["username"] != u.User.Username() || row["username"] != row["password"] {
			return nil, false
		}
		delete(row, "username")
		if _, exists := row["fingerprint"]; exists {
			return nil, false
		}
	}
	// Existing Rust share encoder rejects lossy/unsupported fields,
	// security settings, noncanonical bandwidth, and ALPN mismatches.
	if roundTrip, ok := encodeRustNodeURI(row); !ok || roundTrip != link {
		return nil, false
	}
	candidate, err := buildImportedProfile([]map[string]any{row})
	if err != nil || rustProfileFields(candidate) != "" {
		return nil, false
	}
	// ProfileProcessor still validates the staged result with actual Meow
	// before any installation; this is only static normalization evidence.
	return candidate, true
}
