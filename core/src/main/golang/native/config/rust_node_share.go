package config

import (
	"crypto/sha256"
	"encoding/hex"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"unicode/utf8"

	"go.yaml.in/yaml/v3"
)

// Use exactly the original file accepted by the running Rust session. The
// Android service owns File-profile authorization and the live group/leaf
// receipt; this helper only verifies a static row and never loads a Go tunnel.
// Digest and URI stay in-process until the user's explicit share confirmation.
func rustNodeShareRow(dir, group, name, profileDigest string) (map[string]any, string) {
	if dir == "" || group == "" || name == "" || !safeShareText(group) || !safeShareText(name) ||
		len(profileDigest) != sha256.Size*2 {
		return nil, ""
	}
	path := filepath.Join(dir, "config.yaml")
	before, err := os.Lstat(path)
	if err != nil || !before.Mode().IsRegular() || before.Size() > rustProfileMax {
		return nil, ""
	}
	f, err := os.Open(path)
	if err != nil {
		return nil, ""
	}
	defer f.Close()
	stat, err := f.Stat()
	if err != nil || !os.SameFile(before, stat) || !stat.Mode().IsRegular() {
		return nil, ""
	}
	data, err := io.ReadAll(io.LimitReader(f, rustProfileMax+1))
	if err != nil || len(data) > rustProfileMax || !utf8.Valid(data) {
		return nil, ""
	}
	after, err := os.Lstat(path)
	if err != nil || !os.SameFile(stat, after) || !after.Mode().IsRegular() ||
		after.Size() != int64(len(data)) || after.ModTime() != stat.ModTime() {
		return nil, ""
	}
	hash := sha256.Sum256(data)
	if profileDigest != hex.EncodeToString(hash[:]) || rustProfileFields(data) != "" {
		return nil, ""
	}

	// Parse only after the same strict gate used for Rust startup has rejected
	// unknown profile options, duplicate names/keys, providers, aliases, etc.
	var doc yaml.Node
	if yaml.Unmarshal(data, &doc) != nil {
		return nil, ""
	}
	top, ok := rustPreviewFieldsMap(doc.Content[0], "mode log-level proxies proxy-groups rules")
	if !ok || !rustPreviewIsSequence(top["proxy-groups"]) {
		return nil, ""
	}
	// A static, explicitly named group must contain exactly one direct leaf
	// occurrence. Synthetic GLOBAL, indirect groups and subscription/provider
	// references cannot acquire a share capability by coincidental name.
	memberCount := 0
	for _, g := range top["proxy-groups"].Content {
		fields, ok := rustPreviewFieldsMap(g, "name type proxies url interval tolerance lazy")
		if !ok || rustPreviewScalarString(fields["name"]) != group {
			continue
		}
		for _, item := range fields["proxies"].Content {
			if rustPreviewScalarString(item) == name {
				memberCount++
			}
		}
	}
	if memberCount != 1 {
		return nil, ""
	}
	var row map[string]any
	for _, p := range top["proxies"].Content {
		// The strict gate already verified mapping structure and unique
		// names; avoid decoding thousands of unrelated credential rows.
		var matches bool
		for i := 0; i < len(p.Content); i += 2 {
			if p.Content[i].Value == "name" {
				matches = rustPreviewScalarString(p.Content[i+1]) == name
				break
			}
		}
		if !matches {
			continue
		}
		// Decode exactly the original leaf (not a Go parsed/defaulted proxy).
		if row != nil || p.Decode(&row) != nil {
			return nil, ""
		}
	}
	if row == nil {
		return nil, ""
	}
	rowHash := shareRowDigest(row)
	if rowHash == [sha256.Size]byte{} {
		return nil, ""
	}
	return row, hex.EncodeToString(rowHash[:])
}

// Both pinned engines interpret only these conservative bandwidth strings
// equivalently. Meow additionally accepts lowercase units and surrounding
// whitespace; Mihomo would silently interpret those as zero. Never normalize
// by guessing or overflow an explicit limit.
var rustShareBandwidth = regexp.MustCompile(`^[0-9]{1,6}( [KMGT]?[Bb]ps)?$`)

func encodeRustNodeURI(row map[string]any) (string, bool) {
	switch row["type"] {
	case "hysteria2":
		for _, key := range []string{"up", "down"} {
			if value, exists := row[key]; exists {
				rate, ok := value.(string)
				if !ok || !rustShareBandwidth.MatchString(rate) {
					return "", false
				}
			}
		}
		// The pinned Meow backend supports only h3 on HY2. Do not encode
		// alternative/empty/duplicate ALPN or change string/list semantics.
		if v, exists := row["alpn"]; exists {
			alpn, ok := v.([]any)
			if !ok || len(alpn) != 1 || alpn[0] != "h3" {
				return "", false
			}
		}
	case "anytls":
		// Meow's UDP is opt-in; the existing share parser enables UDP.
		// Existing encoder rejects all unrepresentable pool/TLS parameters.
		if row["udp"] != true {
			return "", false
		}
	default:
		// The current strict Rust preview rejects explicit VLESS xudp, while
		// the pinned link encoder requires it. Never infer the packet mode
		// from a missing field or synthesize REALITY/authentication settings.
		return "", false
	}
	return encodeNodeURI(row)
}

func QueryRustNodeShare(dir, group, name, profileDigest string) string {
	if !rustImportOnly.Load() {
		return ""
	}
	row, digest := rustNodeShareRow(dir, group, name, profileDigest)
	if row == nil {
		return ""
	}
	if _, ok := encodeRustNodeURI(row); !ok {
		return ""
	}
	return digest
}

func ExportRustNodeShare(dir, group, name, profileDigest, rowDigest string) string {
	if !rustImportOnly.Load() || len(rowDigest) != sha256.Size*2 {
		return ""
	}
	row, digest := rustNodeShareRow(dir, group, name, profileDigest)
	if row == nil || digest != rowDigest {
		return ""
	}
	uri, ok := encodeRustNodeURI(row)
	if !ok {
		return ""
	}
	return uri
}
