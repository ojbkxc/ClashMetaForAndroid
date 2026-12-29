package config

// This is an OFFLINE permission boundary before Meow's own validation, not a
// second implementation of Meow or a YAML converter. Meow deliberately
// accepts some desktop-only keys but ignores them on Android. Never silently
// drop an unsupported policy, tunnel option or credential.
import (
	"bytes"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"unicode/utf8"

	"go.yaml.in/yaml/v3"
)

var rustImportOnly atomic.Bool

func EnableRustImportOnly() { rustImportOnly.Store(true) }

const rustProfileMax = 8 << 20

// Returns an in-process runtime document or a fixed error code. The former
// contains credentials: never include it in a message, URL, notification or log.
func RustProfileCheck(dir string) string {
	f, err := os.Open(filepath.Join(dir, "config.yaml"))
	if err != nil {
		return "read"
	}
	defer f.Close()
	data, err := io.ReadAll(io.LimitReader(f, rustProfileMax+1))
	if err != nil || len(data) > rustProfileMax || !utf8.Valid(data) {
		return "read"
	}
	if reason := rustProfileFields(data); reason != "" {
		return reason
	}
	// Operate on YAML nodes rather than deserializing into a permissive model:
	// preserve scalars verbatim, including quoted IDs and passwords. The
	// original is never touched. Reject options above before adding policy.
	var doc yaml.Node
	if yaml.Unmarshal(data, &doc) != nil {
		return "format"
	}
	mapping := doc.Content[0]
	for _, item := range []struct {
		key   string
		value any
	}{
		{"strict", true}, {"logbook", map[string]bool{"enable": false}},
		{"traffic-ledger", map[string]bool{"enable": false}}, {"connection-notes", false},
	} {
		k, v := new(yaml.Node), new(yaml.Node)
		if k.Encode(item.key) != nil || v.Encode(item.value) != nil {
			return "format"
		}
		mapping.Content = append(mapping.Content, k, v)
	}
	ready, err := yaml.Marshal(&doc)
	if err != nil || len(ready) > rustProfileMax {
		return "format"
	}
	return "ok:" + string(ready)
}
func rustPreviewFieldsMap(n *yaml.Node, allow string) (map[string]*yaml.Node, bool) {
	if n == nil || n.Kind != yaml.MappingNode || n.ShortTag() != "!!map" {
		return nil, false
	}
	out := map[string]*yaml.Node{}
	for i := 0; i < len(n.Content); i += 2 {
		k := n.Content[i]
		key := k.Value
		if k.Kind != yaml.ScalarNode || k.ShortTag() != "!!str" || key == "" || strings.ContainsAny(key, " \t\n") || !strings.Contains(" "+allow+" ", " "+key+" ") || out[key] != nil {
			return nil, false
		}
		out[key] = n.Content[i+1]
	}
	return out, true
}
func rustPreviewScalarString(v *yaml.Node) string {
	if v == nil || v.Kind != yaml.ScalarNode || v.ShortTag() != "!!str" {
		return ""
	}
	return v.Value
}
func rustPreviewIsSequence(v *yaml.Node) bool {
	return v != nil && v.Kind == yaml.SequenceNode && v.ShortTag() == "!!seq"
}
func rustPreviewNoAlias(n *yaml.Node, depth int) bool {
	if depth > 32 || n.Kind == yaml.AliasNode || n.Anchor != "" || n.Style&yaml.TaggedStyle != 0 {
		return false
	}
	for _, child := range n.Content {
		if !rustPreviewNoAlias(child, depth+1) {
			return false
		}
	}
	return true
}
func rustProfileFields(data []byte) string {
	var doc, extra yaml.Node
	dec := yaml.NewDecoder(bytes.NewReader(data))
	if dec.Decode(&doc) != nil || len(doc.Content) != 1 || dec.Decode(&extra) != io.EOF || !rustPreviewNoAlias(&doc, 0) {
		return "format"
	}
	top, ok := rustPreviewFieldsMap(doc.Content[0], "mode log-level proxies proxy-groups rules")
	if !ok {
		return "profile_options"
	}
	if mode := top["mode"]; mode != nil && rustPreviewScalarString(mode) != "rule" && rustPreviewScalarString(mode) != "global" {
		return "mode"
	}
	names := map[string]bool{"DIRECT": true, "REJECT": true, "GLOBAL": true}
	ps := top["proxies"]
	if !rustPreviewIsSequence(ps) || len(ps.Content) == 0 || len(ps.Content) > 4096 {
		return "proxies"
	}
	opts := map[string]string{
		"http":      "username password tls sni skip-cert-verify",
		"socks5":    "username password tls skip-cert-verify udp",
		"anytls":    "password sni skip-cert-verify udp alpn idle-session-check-interval idle-session-timeout min-idle-session",
		"hysteria2": "password sni skip-cert-verify alpn up down",
		"vless":     "uuid tls servername udp network flow client-fingerprint reality-opts",
	}
	for _, p := range ps.Content {
		if p.Kind != yaml.MappingNode {
			return "proxies"
		}
		t := ""
		for i := 0; i < len(p.Content); i += 2 {
			if p.Content[i].Value == "type" {
				t = rustPreviewScalarString(p.Content[i+1])
			}
		}
		spec, ok := opts[t]
		if !ok {
			return "protocol"
		}
		m, ok := rustPreviewFieldsMap(p, "name type server port "+spec)
		if !ok {
			return "node_options"
		}
		name := rustPreviewScalarString(m["name"])
		if name == "" || names[name] || strings.Contains(name, ",") || rustPreviewScalarString(m["server"]) == "" || m["port"] == nil || m["port"].ShortTag() != "!!int" {
			return "proxies"
		}
		names[name] = true
		if (t == "anytls" || t == "hysteria2") && rustPreviewScalarString(m["password"]) == "" {
			return "credentials"
		}
		if t == "vless" {
			if rustPreviewScalarString(m["uuid"]) == "" {
				return "credentials"
			}
			if net := m["network"]; net != nil && rustPreviewScalarString(net) != "tcp" {
				return "node_options"
			}
			if r := m["reality-opts"]; r != nil {
				vals, ok := rustPreviewFieldsMap(r, "public-key short-id")
				if !ok || rustPreviewScalarString(vals["public-key"]) == "" || rustPreviewScalarString(m["servername"]) == "" || m["tls"] == nil || m["tls"].Value != "true" {
					return "reality"
				}
			}
		}
		for _, key := range []string{"tls", "udp", "skip-cert-verify"} {
			if v := m[key]; v != nil && (v.ShortTag() != "!!bool" || (v.Value != "true" && v.Value != "false")) {
				return "node_options"
			}
		}
		for _, key := range []string{"password", "username", "sni", "servername", "flow", "client-fingerprint", "uuid"} {
			if v := m[key]; v != nil && rustPreviewScalarString(v) == "" {
				return "credentials"
			}
		}
		if a := m["alpn"]; a != nil {
			if !rustPreviewIsSequence(a) {
				return "node_options"
			}
			for _, v := range a.Content {
				if rustPreviewScalarString(v) == "" {
					return "node_options"
				}
			}
		}
	}
	groups := top["proxy-groups"]
	if groups != nil {
		if !rustPreviewIsSequence(groups) {
			return "groups"
		}
		var members []string
		for _, g := range groups.Content {
			m, ok := rustPreviewFieldsMap(g, "name type proxies url interval tolerance lazy")
			if !ok {
				return "groups"
			}
			name := rustPreviewScalarString(m["name"])
			t := rustPreviewScalarString(m["type"])
			if name == "" || names[name] || strings.Contains(name, ",") || (t != "select" && t != "url-test" && t != "fallback") || !rustPreviewIsSequence(m["proxies"]) || len(m["proxies"].Content) == 0 {
				return "groups"
			}
			names[name] = true
			for _, v := range m["proxies"].Content {
				members = append(members, rustPreviewScalarString(v))
			}
		}
		for _, v := range members {
			if !names[v] {
				return "groups"
			}
		}
	}
	rules := top["rules"]
	if !rustPreviewIsSequence(rules) || len(rules.Content) == 0 {
		return "rules"
	}
	for i, v := range rules.Content {
		args := strings.Split(rustPreviewScalarString(v), ",")
		for j := range args {
			args[j] = strings.TrimSpace(args[j])
		}
		if len(args) == 2 && args[0] == "MATCH" && names[args[1]] && i == len(rules.Content)-1 {
			return ""
		}
		if len(args) != 3 || !names[args[2]] || args[1] == "" {
			return "rules"
		}
		switch args[0] {
		case "DOMAIN", "DOMAIN-SUFFIX", "DOMAIN-KEYWORD":
		default:
			return "rules"
		}
	}
	return "rules" // never invent a DIRECT fallthrough
}
