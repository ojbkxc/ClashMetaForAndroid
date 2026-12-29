package config

import (
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"net/url"
	"sort"
	"strconv"
	"strings"

	MC "github.com/metacubex/mihomo/config"
)

// Validate only source-authored parameters. Do not guess missing identities or
// downgrade an explicitly requested security mode. Leave ordinary complete
// settings to the pinned adapter's validation.
func preflightShareLine(line string, index int) error {
	scheme, body, _ := strings.Cut(line, "://")
	if scheme == "vmess" {
		// VMess also has a legacy Base64 JSON form. Do not apply URL
		// userinfo rules to it; only catch authored header fields that
		// the pinned converter would silently ignore.
		if raw, ok := decodeShareBase64(body); ok {
			var obj map[string]any
			if json.Unmarshal(raw, &obj) == nil {
				for k, v := range obj {
					if unsupportedShareHeader(k) && authoredHeaderValue(v) {
						return rowFailure(index, scheme, "invalid-parameters", nil)
					}
				}
			}
			return nil
		}
	}
	switch scheme {
	case "vmess", "trojan", "vless", "anytls", "hy2", "hysteria2":
	default:
		return nil // other formats keep established converter semantics
	}
	parseLine := line
	if scheme == "hy2" || scheme == "hysteria2" {
		// net/url rejects the port-list notation handled by the upstream
		// Hysteria2 converter. Remove only that list for parameter inspection.
		start := strings.Index(parseLine, "://") + 3
		end := len(parseLine)
		if n := strings.IndexAny(parseLine[start:], "/?#"); n >= 0 {
			end = start + n
		}
		authority := parseLine[start:end]
		lastColon := strings.LastIndex(authority, ":")
		if lastColon > strings.LastIndex(authority, "@") && lastColon > strings.LastIndex(authority, "]") {
			port := authority[lastColon+1:]
			if n := strings.IndexAny(port, ",-"); n >= 0 && n > 0 {
				parseLine = parseLine[:start+lastColon+1] + port[:n] + parseLine[end:]
			}
		}
	}
	u, err := url.Parse(parseLine)
	if err != nil {
		return rowFailure(index, scheme, "invalid-parameters", nil)
	}
	q, err := url.ParseQuery(u.RawQuery)
	if err != nil {
		return rowFailure(index, scheme, "invalid-parameters", nil)
	}
	for key, values := range q {
		// URI forms don't support arbitrary header maps or a custom UA;
		// preserve these only in native/foreign JSON with exact mapping.
		if unsupportedShareHeader(key) {
			for _, value := range values {
				if value != "" {
					return rowFailure(index, scheme, "invalid-parameters", nil)
				}
			}
		}
		// Identical repeated parameters are not ambiguous. Reject only
		// conflicting values of fields the converter actually interprets.
		determinate := false
		switch key {
		case "security", "pbk", "sid", "fp", "sni", "flow", "encryption", "alpn", "insecure", "type", "headerType", "path", "host", "ed", "eh", "mode", "extra", "method", "pcs", "packetEncoding", "serviceName", "support-x25519mlkem768", "obfs", "obfs-password", "pinSHA256", "hpkp", "up", "down":
			determinate = true
		}
		if determinate && len(values) > 1 {
			for _, value := range values[1:] {
				if value != values[0] {
					return rowFailure(index, scheme, "invalid-parameters", nil)
				}
			}
		}
		// The upstream URI parser is case-sensitive. A mislabeled security
		// field must not silently vanish or downgrade the configured mode.
		if key != strings.ToLower(key) {
			switch strings.ToLower(key) {
			case "security", "pbk", "sid", "insecure":
				return rowFailure(index, scheme, "invalid-parameters", nil)
			}
		}
	}
	if scheme == "vmess" || scheme == "trojan" {
		return nil
	}
	if u.User == nil || u.User.String() == "" {
		return rowFailure(index, scheme, "missing-auth", nil)
	}
	if scheme == "vless" {
		if raw := q.Get("allowInsecure"); raw != "" {
			if enabled, err := strconv.ParseBool(raw); err != nil || enabled {
				// The pinned VLESS link converter ignores this option;
				// do not claim that a meaningful value was preserved.
				return rowFailure(index, scheme, "invalid-parameters", nil)
			}
		}
		if _, present := u.User.Password(); present || u.User.Username() == "" {
			return rowFailure(index, scheme, "invalid-parameters", nil)
		}
		security := strings.ToLower(q.Get("security"))
		switch security {
		case "reality":
			if strings.TrimSpace(q.Get("pbk")) == "" {
				return rowFailure(index, scheme, "missing-reality-key", nil)
			}
		case "":
			// Historical share exporters sometimes include the authored
			// Reality key without the security label. The existing core
			// adapter recognizes that key; do not discard it.
			if q.Get("pbk") != "" {
				security = "reality"
			} else if q.Get("sid") != "" {
				return rowFailure(index, scheme, "missing-reality-key", nil)
			}
		case "none", "tls", "xtls":
			if q.Get("pbk") != "" || q.Get("sid") != "" {
				return rowFailure(index, scheme, "invalid-reality", nil)
			}
		default:
			return rowFailure(index, scheme, "invalid-parameters", nil)
		}
		if value := q.Get("support-x25519mlkem768"); value != "" {
			if _, err := strconv.ParseBool(value); err != nil || security != "reality" {
				return rowFailure(index, scheme, "invalid-reality", nil)
			}
		}
	}
	if scheme == "anytls" {
		// These spellings are not supported by the pinned AnyTLS URI
		// converter. Do not silently discard a nonempty authored value.
		if q.Get("fp") != "" || q.Get("fingerprint") != "" {
			return rowFailure(index, scheme, "invalid-parameters", nil)
		}
		if password, present := u.User.Password(); present && password == "" {
			return rowFailure(index, scheme, "missing-auth", nil)
		}
		// The pinned converter only represents 0/1 without ambiguity.
		if value := q.Get("insecure"); value != "" && value != "0" && value != "1" {
			return rowFailure(index, scheme, "invalid-parameters", nil)
		}
	}
	if scheme == "hy2" || scheme == "hysteria2" {
		if value := q.Get("insecure"); value != "" {
			if _, err := strconv.ParseBool(value); err != nil {
				return rowFailure(index, scheme, "invalid-parameters", nil)
			}
		}
	}
	return nil
}

func unsupportedShareHeader(key string) bool {
	switch strings.ToLower(key) {
	case "user-agent", "user_agent", "useragent", "headers":
		return true
	default:
		return false
	}
}

func authoredHeaderValue(value any) bool {
	switch v := value.(type) {
	case nil:
		return false
	case string:
		return v != ""
	case map[string]any:
		return len(v) != 0
	case []any:
		return len(v) != 0
	default:
		return true
	}
}

func validateImportedAuthentication(row map[string]any, index int) error {
	switch safeProtocol(row["type"]) {
	case "vless", "vmess":
		if value, ok := row["uuid"].(string); !ok || value == "" {
			return rowFailure(index, row["type"], "missing-auth", nil)
		}
	case "anytls", "hysteria2", "ss", "ssr", "trojan":
		// Password bytes may intentionally include whitespace and special
		// characters. Do not trim or otherwise rewrite valid strings.
		if value, ok := row["password"].(string); !ok || value == "" {
			return rowFailure(index, row["type"], "missing-auth", nil)
		}
		if safeProtocol(row["type"]) == "hysteria2" {
			if obfs, _ := row["obfs"].(string); obfs != "" && obfs != "none" && obfs != "plain" {
				if password, ok := row["obfs-password"].(string); !ok || password == "" {
					return rowFailure(index, row["type"], "invalid-parameters", nil)
				}
			}
		}
	}
	// The imported row now has explicit Reality parameters. Match the
	// pinned adapter's key/short-ID syntax without constructing any connection.
	if opts, ok := row["reality-opts"].(map[string]any); ok && row["type"] == "vless" {
		if publicKey, ok := opts["public-key"].(string); !ok || strings.TrimSpace(publicKey) == "" {
			return rowFailure(index, row["type"], "missing-reality-key", nil)
		} else if decoded, err := base64.RawURLEncoding.DecodeString(publicKey); err != nil || len(decoded) != 32 {
			return rowFailure(index, row["type"], "invalid-reality", nil)
		}
		if raw, exists := opts["short-id"]; exists {
			shortID, ok := raw.(string)
			if _, err := hex.DecodeString(shortID); !ok || err != nil || len(shortID) > 16 {
				return rowFailure(index, row["type"], "invalid-reality", nil)
			}
		}
	}
	if err := validateRealityRow(row); err != nil {
		reason := "invalid-reality"
		if err == errRealityMissingPublicKey {
			reason = "missing-reality-key"
		}
		return rowFailure(index, row["type"], reason, err)
	}
	return nil
}

// Mirror exact-field-first, case-folded underscore/hyphen matching for
// native maps without changing them. Ambiguous multiple aliases are not
// guessed or used as proof that a mandatory credential exists.
func coreImportField(row any, key string) any {
	var result any
	matches := 0
	accept := func(k string, v any) {
		if strings.EqualFold(strings.ReplaceAll(k, "_", "-"), key) {
			result = v
			matches++
		}
	}
	switch m := row.(type) {
	case map[string]any:
		if value, exists := m[key]; exists {
			return value
		}
		for k, value := range m {
			accept(k, value)
		}
	case map[any]any:
		if value, exists := m[key]; exists {
			return value
		}
		for k, value := range m {
			if name, ok := k.(string); ok {
				accept(name, value)
			}
		}
	}
	if matches == 1 {
		return result
	}
	return nil
}

// Check required native credentials before evaluating staged adapters, never
// while loading an existing historical profile. Hysteria2's native password
// is optional (unlike share links), including Realm configs; do not impose
// stricter credentials on native authored profiles. Do not rewrite any fields.
func validatePrimaryImportAuthentication(cfg *MC.RawConfig) error {
	check := func(index int, row map[string]any) error {
		switch safeProtocol(row["type"]) {
		case "vless", "anytls":
			key := "uuid"
			if row["type"] == "anytls" {
				key = "password"
			}
			value := coreImportField(row, key)
			if value == nil || value == "" {
				return rowFailure(index, row["type"], "missing-auth", nil)
			}
			if row["type"] == "vless" {
				opts := coreImportField(row, "reality-opts")
				if key, ok := coreImportField(opts, "public-key").(string); ok && key != "" {
					decoded, err := base64.RawURLEncoding.DecodeString(key)
					if err != nil || len(decoded) != 32 {
						return rowFailure(index, row["type"], "invalid-reality", nil)
					}
					if sid, ok := coreImportField(opts, "short-id").(string); ok {
						if _, err := hex.DecodeString(sid); err != nil || len(sid) > 16 {
							return rowFailure(index, row["type"], "invalid-reality", nil)
						}
					}
				}
			}
		case "hysteria2":
			// Existing core requires a secret when an explicit additional
			// obfs mode is enabled. This check only labels the validation error.
			if mode, ok := coreImportField(row, "obfs").(string); ok && mode != "" && mode != "none" && mode != "plain" {
				value := coreImportField(row, "obfs-password")
				if value == nil || value == "" {
					return rowFailure(index, row["type"], "invalid-parameters", nil)
				}
			}
		}
		return nil
	}
	for i, row := range cfg.Proxy {
		if err := check(i+1, row); err != nil {
			return err
		}
	}
	names := make([]string, 0, len(cfg.ProxyProvider))
	for name := range cfg.ProxyProvider {
		names = append(names, name)
	}
	sort.Strings(names) // stable error ordering, provider names remain private
	for _, name := range names {
		switch payload := cfg.ProxyProvider[name]["payload"].(type) {
		case []map[string]any:
			for i, row := range payload {
				if err := check(i+1, row); err != nil {
					return err
				}
			}
		case []any:
			for i, item := range payload {
				if row, ok := item.(map[string]any); ok {
					if err := check(i+1, row); err != nil {
						return err
					}
				}
			}
		}
	}
	return nil
}
