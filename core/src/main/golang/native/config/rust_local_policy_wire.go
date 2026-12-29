package config

import (
	"bytes"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"unicode/utf8"
)

const maxRustLocalPolicyRequest = 384 << 10
const maxRustLocalPolicyWire = 16 << 20

func wipeRustPolicyBytes(value []byte) {
	for i := range value {
		value[i] = 0
	}
}

// Detect duplicate keys (including nested row fields) and limit nesting
// before decoding the internal typed policy. No trailing JSON values.
func rustPolicyUniqueJSON(request []byte) bool {
	d := json.NewDecoder(bytes.NewReader(request))
	var walk func(int) bool
	walk = func(depth int) bool {
		if depth > 16 {
			return false
		}
		t, err := d.Token()
		if err != nil {
			return false
		}
		switch t {
		case json.Delim('{'):
			keys := map[string]bool{}
			for d.More() {
				k, err := d.Token()
				name, ok := k.(string)
				if err != nil || !ok || keys[name] || !walk(depth+1) {
					return false
				}
				keys[name] = true
			}
			t, err = d.Token()
			return err == nil && t == json.Delim('}')
		case json.Delim('['):
			for d.More() {
				if !walk(depth + 1) {
					return false
				}
			}
			t, err = d.Token()
			return err == nil && t == json.Delim(']')
		case json.Delim('}'), json.Delim(']'):
			return false
		default:
			return true
		}
	}
	if !walk(0) {
		return false
	}
	_, err := d.Token()
	return err == io.EOF
}

// RustLocalPolicyWire is an internal import-only operation. It reads the
// original regular config file exactly once and never mutates a subscription,
// starts an engine or transports a secret to Binder or the UI.
func RustLocalPolicyWire(dir string, request []byte) string {
	fail := func(code string) string {
		value, _ := json.Marshal(RustLocalPolicyPreparation{Error: code})
		return string(value)
	}
	if !rustImportOnly.Load() {
		return fail("purpose_routes_unsupported")
	}
	if len(dir) == 0 || len(dir) > 4096 || !filepath.IsAbs(dir) || !utf8.ValidString(dir) || len(request) == 0 || len(request) > maxRustLocalPolicyRequest || !utf8.Valid(request) {
		return fail("purpose_routes_invalid_policy")
	}
	if !rustPolicyUniqueJSON(request) {
		return fail("purpose_routes_invalid_policy")
	}
	var req RustLocalPolicyPreparationRequest
	decoder := json.NewDecoder(bytes.NewReader(request))
	decoder.DisallowUnknownFields()
	if decoder.Decode(&req) != nil || decoder.Decode(new(any)) != io.EOF {
		return fail("purpose_routes_invalid_policy")
	}
	path := filepath.Join(dir, "config.yaml")
	info, err := os.Lstat(path)
	if err != nil || !info.Mode().IsRegular() || info.Size() > rustProfileMax {
		return fail("read")
	}
	f, err := os.Open(path)
	if err != nil {
		return fail("read")
	}
	defer f.Close()
	opened, err := f.Stat()
	if err != nil || !opened.Mode().IsRegular() || !os.SameFile(info, opened) {
		return fail("read")
	}
	data, err := io.ReadAll(io.LimitReader(f, rustProfileMax+1))
	if err != nil || len(data) > rustProfileMax {
		return fail("read")
	}
	defer wipeRustPolicyBytes(data)
	result := PrepareRustLocalPolicyCandidate(data, req)
	encoded, err := json.Marshal(result)
	if err != nil || len(encoded) > maxRustLocalPolicyWire {
		return fail("purpose_routes_too_large")
	}
	defer wipeRustPolicyBytes(encoded)
	return string(encoded)
}
