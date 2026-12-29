package config

import (
	"bytes"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"unicode"
	"unicode/utf8"

	"go.yaml.in/yaml/v3"
)

// HomeRegionNames is a bounded, display-only projection of the installed
// config's explicit static leaf names, not a configured or running tunnel.
// Never resolve providers, apply config, read credentials into a map, or call
// the full Mihomo parser (which has process-global effects). Only exact
// scalar name/type fields are observed; unsupported shapes remain unknown.
// ProfileManager provides the active installed UUID and owns its file lock.
func HomeRegionNames(dir string) string {
	path := filepath.Join(dir, "config.yaml")
	before, err := os.Lstat(path)
	if err != nil || !before.Mode().IsRegular() || before.Size() < 1 || before.Size() > rustProfileMax {
		return ""
	}
	file, err := os.Open(path)
	if err != nil {
		return ""
	}
	defer file.Close()
	stat, err := file.Stat()
	if err != nil || !os.SameFile(before, stat) || !stat.Mode().IsRegular() {
		return ""
	}
	data, err := io.ReadAll(io.LimitReader(file, rustProfileMax+1))
	if err != nil || len(data) > rustProfileMax || !utf8.Valid(data) {
		return ""
	}
	after, err := os.Lstat(path)
	if err != nil || !os.SameFile(stat, after) || after.Size() != int64(len(data)) || after.ModTime() != stat.ModTime() {
		return ""
	}
	names, ok := homeRegionNames(data)
	if !ok {
		return ""
	}
	result, err := json.Marshal(names)
	if err != nil {
		return ""
	}
	return string(result)
}

func homeRegionNames(data []byte) ([]string, bool) {
	if len(data) == 0 || len(data) > rustProfileMax || !utf8.Valid(data) {
		return nil, false
	}
	dec := yaml.NewDecoder(bytes.NewReader(data))
	var doc, extra yaml.Node
	if dec.Decode(&doc) != nil || dec.Decode(&extra) != io.EOF || len(doc.Content) != 1 {
		return nil, false
	}
	if !safeHomeRegionTree(&doc, 0, new(int)) {
		return nil, false
	}
	root := doc.Content[0]
	if root.Kind != yaml.MappingNode || len(root.Content)%2 != 0 {
		return nil, false
	}
	var proxies *yaml.Node
	seen := map[string]bool{}
	for i := 0; i < len(root.Content); i += 2 {
		k := root.Content[i]
		if k.Kind != yaml.ScalarNode || k.Tag != "!!str" || seen[k.Value] {
			return nil, false
		}
		seen[k.Value] = true
		if k.Value == "proxies" {
			proxies = root.Content[i+1]
		}
	}
	names := make([]string, 0)
	if proxies == nil || (proxies.Kind == yaml.ScalarNode && proxies.Tag == "!!null") {
		return names, true
	}
	if proxies.Kind != yaml.SequenceNode || len(proxies.Content) > 4096 {
		return nil, false
	}
	known := map[string]bool{}
	for _, item := range proxies.Content {
		if item.Kind != yaml.MappingNode || len(item.Content)%2 != 0 {
			return nil, false
		}
		var name, kind string
		fields := map[string]bool{}
		for i := 0; i < len(item.Content); i += 2 {
			key, v := item.Content[i], item.Content[i+1]
			if key.Kind != yaml.ScalarNode || key.Tag != "!!str" || fields[key.Value] {
				return nil, false
			}
			fields[key.Value] = true
			switch key.Value {
			case "name", "type":
				if v.Kind != yaml.ScalarNode || v.Tag != "!!str" {
					return nil, false
				}
				if key.Value == "name" {
					name = v.Value
				} else {
					kind = strings.ToLower(v.Value)
				}
			}
		}
		if name == "" || len([]rune(name)) > 512 || strings.TrimSpace(name) == "" || strings.IndexFunc(name, unicode.IsControl) >= 0 || known[name] || kind == "" {
			return nil, false
		}
		known[name] = true
		// The local actions and unsupported/opaque types do not represent a
		// known remote node. Use an explicit list of common validated leaves.
		switch kind {
		case "ss", "ssr", "vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic", "anytls", "socks5", "http", "wireguard", "ssh", "snell", "mieru", "masque", "juicity", "naive":
			names = append(names, name)
		}
	}
	return names, true
}

// Reject anchors, aliases, merges and duplicate mapping keys without expanding
// YAML aliases or evaluating configuration. All work is bounded by document bytes,
// depth and scalar/collection node count. Unsupported metadata is simply absent.
func safeHomeRegionTree(n *yaml.Node, depth int, count *int) bool {
	(*count)++
	if depth > 32 || *count > 300000 || n.Anchor != "" || n.Kind == yaml.AliasNode || n.Tag == "!!merge" {
		return false
	}
	if n.Kind == yaml.MappingNode {
		if len(n.Content)%2 != 0 {
			return false
		}
		seen := make(map[string]bool, len(n.Content)/2)
		for i := 0; i < len(n.Content); i += 2 {
			key := n.Content[i]
			if key.Kind != yaml.ScalarNode || seen[key.Tag+"\x00"+key.Value] {
				return false
			}
			seen[key.Tag+"\x00"+key.Value] = true
		}
	}
	for _, c := range n.Content {
		if !safeHomeRegionTree(c, depth+1, count) {
			return false
		}
	}
	return true
}
