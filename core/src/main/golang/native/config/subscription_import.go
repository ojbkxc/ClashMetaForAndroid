package config

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/url"
	"os"
	"strconv"
	"strings"
	"unicode"
	"unicode/utf8"

	"github.com/metacubex/mihomo/common/convert"
	MC "github.com/metacubex/mihomo/config"
)

// Only the primary staging profile is normalized. Provider caches already use
// Mihomo's own parser; native Clash YAML/JSON (including encrypted profiles)
// must retain their original bytes, routing rules, groups and metadata.
const (
	maxShareSubscriptionBytes = 8 << 20
	maxShareSubscriptionNodes = 4096
	importSelector            = "PROXY"
)

var shareTypes = map[string]string{
	"ss": "ss", "ssr": "ssr", "vmess": "vmess", "vless": "vless",
	"trojan": "trojan", "hysteria": "hysteria", "hysteria2": "hysteria2", "hy2": "hysteria2",
	"anytls": "anytls", "tuic": "tuic",
}

// An existing native configuration or a non-subscription file is always
// handed to the established profile validator. Large native configurations
// are not subjected to the share-list conversion bound.
func normalizePrimarySubscription(file string, previous ...[]byte) error {
	return normalizePrimarySubscriptionForEngine(file, false, previous...)
}

func normalizePrimarySubscriptionForEngine(file string, rustLocalShare bool, previous ...[]byte) error {
	info, err := os.Stat(file)
	if err != nil {
		return errDownloadStorage
	}
	if info.Size() > maxShareSubscriptionBytes {
		return nil
	}
	data, err := os.ReadFile(file)
	if err != nil {
		return errDownloadStorage
	}
	normalized, changed, err := normalizeSubscriptionBytes(data)
	if err != nil {
		return err
	}
	if !changed {
		return nil
	}
	if len(previous) > 0 {
		normalized = preserveGeneratedWebSocketUserAgents(data, normalized, previous[0])
	}
	// Only a new, source-less local Rust file containing one exact share
	// from our encoder may receive the lossless compatibility normalization.
	if rustLocalShare {
		if _, shared := rustLocalSharedLink(data); shared != nil {
			candidate, ok := normalizeRustLocalSharedProfile(data, normalized)
			if !ok {
				return rowFailure(1, shared.Scheme, "unsupported-format", nil)
			}
			normalized = candidate
		}
	}
	// Reuse the existing atomic, private staging write. Installation still
	// requires full core validation and ProfileProcessor's file/DB transaction.
	return storeDownload(file, bytes.NewReader(normalized))
}

func nativeProfile(data []byte) bool {
	raw, err := MC.UnmarshalRawConfig(data)
	return err == nil && (len(raw.Proxy) != 0 || len(raw.ProxyProvider) != 0)
}

func decodeShareBase64(text string) ([]byte, bool) {
	for _, encoding := range []*base64.Encoding{
		base64.StdEncoding.Strict(), base64.RawStdEncoding.Strict(),
		base64.URLEncoding.Strict(), base64.RawURLEncoding.Strict(),
	} {
		if decoded, err := encoding.DecodeString(text); err == nil {
			return decoded, true
		}
	}
	return nil, false
}

// The outer subscription encoding may contain wrapped ASCII lines. Never
// accept a URL, HTML response, JSON API error or arbitrary text as a node.
func decodeShareEnvelope(data []byte) ([]byte, bool) {
	if len(data) == 0 || len(data) > maxShareSubscriptionBytes {
		return nil, false
	}
	text := strings.Map(func(r rune) rune {
		switch r {
		case ' ', '\t', '\r', '\n':
			return -1
		default:
			return r
		}
	}, string(bytes.TrimPrefix(data, []byte{0xef, 0xbb, 0xbf})))
	decoded, ok := decodeShareBase64(text)
	return decoded, ok && len(decoded) > 0 && utf8.Valid(decoded)
}

// Detect a share list only when at least one complete line names a supported
// URI scheme. The rest must be supported too; do not silently drop nodes
// from a mixed, truncated or malformed list. Blank and comment lines are
// harmless. No URLs from the body are independently downloaded.
func shareList(data []byte) ([]string, bool, error) {
	if !utf8.Valid(data) {
		return nil, false, nil
	}
	var lines []string
	found := false
	var invalid error
	index := 0
	text := strings.TrimPrefix(string(data), "\ufeff")
	for _, raw := range strings.Split(text, "\n") {
		line := strings.TrimSpace(raw)
		if line == "" || strings.HasPrefix(line, "#") || strings.HasPrefix(line, "//") {
			continue
		}
		index++
		scheme, body, ok := strings.Cut(line, "://")
		_, supported := shareTypes[strings.ToLower(scheme)]
		if !ok || !supported {
			if invalid == nil {
				invalid = rowFailure(index, scheme, "unsupported-format", nil)
			}
			continue
		}
		found = true
		if body == "" || strings.ContainsFunc(line, unicode.IsControl) {
			if invalid == nil {
				invalid = rowFailure(index, scheme, "invalid-parameters", nil)
			}
			continue
		}
		if len(lines) >= maxShareSubscriptionNodes {
			return nil, true, errDownloadInvalid
		}
		// Normalize the scheme only. The rest of the URI is case-sensitive.
		lines = append(lines, strings.ToLower(scheme)+"://"+body)
	}
	if !found {
		return nil, false, nil
	}
	if invalid != nil {
		return nil, true, invalid
	}
	if len(lines) == 0 {
		return nil, true, errDownloadInvalid
	}
	return lines, true, nil
}

// The pinned SSR converter expects the nested fields in raw URL-safe Base64.
// Canonicalize padded/standard variants without changing decoded values, and
// catch malformed authentication or parameters instead of silently losing them.
func canonicalSSR(line string) (string, error) {
	raw, ok := decodeShareBase64(strings.TrimPrefix(line, "ssr://"))
	if !ok || !utf8.Valid(raw) {
		return "", errDownloadInvalid
	}
	server, query, ok := strings.Cut(string(raw), "/?")
	if !ok {
		return "", errDownloadInvalid
	}
	fields := strings.Split(server, ":")
	if len(fields) != 6 || fields[0] == "" || fields[2] == "" || fields[3] == "" || fields[4] == "" {
		return "", errDownloadInvalid
	}
	port, err := strconv.Atoi(fields[1])
	if err != nil || port < 1 || port > 65535 {
		return "", errDownloadInvalid
	}
	password, ok := decodeShareBase64(fields[5])
	if !ok || len(password) == 0 || !utf8.Valid(password) {
		return "", errDownloadInvalid
	}
	fields[5] = base64.RawURLEncoding.EncodeToString(password)
	params, err := url.ParseQuery(query)
	if err != nil {
		return "", errDownloadInvalid
	}
	for key, values := range params {
		if len(values) != 1 {
			return "", errDownloadInvalid
		}
		switch key {
		case "remarks", "group", "obfsparam", "protoparam":
			value, ok := decodeShareBase64(values[0])
			if !ok || !utf8.Valid(value) {
				return "", errDownloadInvalid
			}
			params.Set(key, base64.RawURLEncoding.EncodeToString(value))
		case "udpport", "uot":
			// Historical SSR share metadata handled by the pinned converter.
			// Never synthesize a different protocol or transport.
		default:
			return "", errDownloadInvalid
		}
	}
	canonical := strings.Join(fields, ":") + "/?" + params.Encode()
	return "ssr://" + base64.RawURLEncoding.EncodeToString([]byte(canonical)), nil
}

func validConvertedPort(value any) bool {
	var port int
	switch x := value.(type) {
	case string:
		n, err := strconv.Atoi(x)
		if err != nil {
			return false
		}
		port = n
	case int:
		port = x
	case float64:
		if x < 1 || x > 65535 || x != float64(int(x)) {
			return false
		}
		port = int(x)
	default:
		return false
	}
	return port >= 1 && port <= 65535
}

// JSON would otherwise replace malformed UTF-8 in an encoded credential.
func validConvertedText(value any) bool {
	switch x := value.(type) {
	case string:
		return utf8.ValidString(x)
	case []string:
		for _, item := range x {
			if !utf8.ValidString(item) {
				return false
			}
		}
	case []any:
		for _, item := range x {
			if !validConvertedText(item) {
				return false
			}
		}
	case map[string]string:
		for key, item := range x {
			if !utf8.ValidString(key) || !utf8.ValidString(item) {
				return false
			}
		}
	case map[string]any:
		for key, item := range x {
			if !utf8.ValidString(key) || !validConvertedText(item) {
				return false
			}
		}
	}
	return true
}

func convertShareList(lines []string) (config []byte, err error) {
	// Defense in depth for malformed third-party share links: no panic or
	// exception details may cross the app bridge or expose URI credentials.
	defer func() {
		if recover() != nil {
			config, err = nil, errDownloadInvalid
		}
	}()
	for i, line := range lines {
		if err := preflightShareLine(line, i+1); err != nil {
			return nil, err
		}
		if strings.HasPrefix(line, "ssr://") {
			canonical, err := canonicalSSR(line)
			if err != nil {
				return nil, rowFailure(i+1, "ssr", "invalid-parameters", nil)
			}
			lines[i] = canonical
		}
	}
	rows, err := convertShareSafely([]byte(strings.Join(lines, "\n")))
	if err != nil || len(rows) != len(lines) || len(rows) == 0 {
		// Only scan individual records on a failed batch. A successful batch
		// retains the historical upstream duplicate-name behavior.
		for i, line := range lines {
			scheme, _, _ := strings.Cut(line, "://")
			one, err := convertShareSafely([]byte(line))
			if err != nil || len(one) != 1 || one[0]["type"] != shareTypes[scheme] {
				return nil, rowFailure(i+1, scheme, "invalid-parameters", nil)
			}
		}
		return nil, errDownloadInvalid
	}
	for i, row := range rows {
		scheme, _, _ := strings.Cut(lines[i], "://")
		if row["type"] != shareTypes[scheme] {
			return nil, rowFailure(i+1, scheme, "invalid-parameters", nil)
		}
		if scheme == "ss" {
			source, err := url.Parse(lines[i])
			if err != nil {
				return nil, rowFailure(i+1, scheme, "invalid-parameters", nil)
			}
			q, err := url.ParseQuery(source.RawQuery)
			if err != nil || len(q["plugin"]) > 1 || len(q["uot"]) > 1 || len(q["udp-over-tcp"]) > 1 {
				return nil, rowFailure(i+1, scheme, "invalid-parameters", nil)
			}
			if q.Get("plugin") != "" && row["plugin"] == nil {
				return nil, rowFailure(i+1, scheme, "invalid-parameters", nil)
			}
			if q.Get("prefix") != "" {
				return nil, rowFailure(i+1, scheme, "invalid-parameters", nil)
			}
		}
	}
	stabilizeShareWebSocketUserAgents(rows)
	return buildImportedProfile(rows)
}

func convertShareSafely(data []byte) (rows []map[string]any, err error) {
	defer func() {
		if recover() != nil {
			rows, err = nil, errDownloadInvalid
		}
	}()
	return convert.ConvertsV2Ray(data)
}

func buildImportedProfile(rows []map[string]any) ([]byte, error) {
	if len(rows) == 0 || len(rows) > maxShareSubscriptionNodes {
		return nil, errDownloadInvalid
	}
	// The existing converter may generate duplicate labels (for example a
	// literal label already ends with -01). Names are presentation metadata;
	// keep them when possible, supply a deterministic unique safe label
	// otherwise, and never change endpoint or authentication values.
	used := map[string]bool{
		"DIRECT": true, "REJECT": true, "REJECT-DROP": true, "COMPATIBLE": true,
		"PASS": true, "PASS-RULE": true, "GLOBAL": true, importSelector: true,
	}
	names := make([]string, 0, len(rows))
	for i, row := range rows {
		if !validConvertedText(row) {
			return nil, rowFailure(i+1, row["type"], "invalid-parameters", nil)
		}
		if !validConvertedPort(row["port"]) {
			return nil, rowFailure(i+1, row["type"], "invalid-endpoint", nil)
		}
		server, ok := row["server"].(string)
		if !ok || strings.TrimSpace(server) == "" || strings.ContainsFunc(server, unicode.IsControl) {
			return nil, rowFailure(i+1, row["type"], "invalid-endpoint", nil)
		}
		if err := validateImportedAuthentication(row, i+1); err != nil {
			return nil, err
		}
		name, _ := row["name"].(string)
		name = strings.TrimSpace(name)
		if name == "" || !utf8.ValidString(name) || strings.ContainsFunc(name, unicode.IsControl) ||
			len(name) > 256 || strings.ContainsRune(name, ',') {
			name = fmt.Sprintf("Node %d", i+1)
		}
		base := name
		for n := 2; used[name]; n++ {
			name = fmt.Sprintf("%s (%d)", base, n)
		}
		used[name] = true
		row["name"] = name
		names = append(names, name)
	}
	// A node-only feed supplies no routing policy. Expose a single manual
	// selector containing exactly those nodes, with no invented destinations
	// or additional network requests; the user can choose a node as usual.
	data, err := json.Marshal(map[string]any{
		"mode": "rule", "proxies": rows,
		"proxy-groups": []map[string]any{{"name": importSelector, "type": "select", "proxies": names}},
		"rules":        []string{"MATCH," + importSelector},
	})
	if err != nil {
		return nil, errDownloadInvalid
	}
	return data, nil // JSON is valid Clash YAML, validated by the actual core.
}

func normalizeSubscriptionBytes(data []byte) ([]byte, bool, error) {
	if len(data) > maxShareSubscriptionBytes || nativeProfile(data) {
		return data, false, nil
	}
	if result, recognized, err := convertForeignJSON(data); recognized {
		return result, err == nil, err
	}

	if lines, recognized, err := shareList(data); recognized {
		if err != nil {
			return nil, false, err
		}
		result, err := convertShareList(lines)
		return result, err == nil, err
	}
	if result, recognized, err := convertForeignText(data); recognized {
		return result, err == nil, err
	}
	if decoded, ok := decodeShareEnvelope(data); ok {
		if nativeProfile(decoded) {
			return decoded, true, nil
		}
		if result, recognized, err := convertForeignJSON(decoded); recognized {
			return result, err == nil, err
		}

		if lines, recognized, err := shareList(decoded); recognized {
			if err != nil {
				return nil, false, err
			}
			result, err := convertShareList(lines)
			return result, err == nil, err
		}
		if result, recognized, err := convertForeignText(decoded); recognized {
			return result, err == nil, err
		}
	}
	return data, false, nil // established native validation reports invalid formats
}
