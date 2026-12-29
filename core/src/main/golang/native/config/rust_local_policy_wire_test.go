package config

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"go.yaml.in/yaml/v3"
)

func TestRustLocalPolicyWireGateAndSource(t *testing.T) {
	old := rustImportOnly.Load()
	defer rustImportOnly.Store(old)
	root := t.TempDir()
	data := strings.Replace(previewProfile, "name: Test,", "name: 测试线路🚄,", 1)
	data = strings.ReplaceAll(data, "[Test]", "[测试线路🚄]")
	path := filepath.Join(root, "config.yaml")
	if err := os.WriteFile(path, []byte(data), 0600); err != nil {
		t.Fatal(err)
	}
	req := rustCandidateRequest(data)
	wire, _ := json.Marshal(req)
	reply := func(request []byte) RustLocalPolicyPreparation {
		var out RustLocalPolicyPreparation
		if err := json.Unmarshal([]byte(RustLocalPolicyWire(root, request)), &out); err != nil {
			t.Fatal("malformed result")
		}
		return out
	}
	rustImportOnly.Store(false)
	if got := reply(wire); got.OK || got.Error != "purpose_routes_unsupported" {
		t.Fatal("Go runtime admitted preparation")
	}
	rustImportOnly.Store(true)
	got := reply(wire)
	var actual struct {
		Proxies []struct {
			Name string `yaml:"name"`
		} `yaml:"proxies"`
	}
	if !got.OK || got.RuntimeDigest != rustCandidateDigest([]byte(got.YAML)) ||
		yaml.Unmarshal([]byte(got.YAML), &actual) != nil ||
		len(actual.Proxies) != 1 || actual.Proxies[0].Name != "测试线路🚄" ||
		got.Targets["测试线路🚄"].Fingerprint == "" {
		t.Fatalf("unicode/source rejected: %s", got.Error)
	}
	original, err := os.ReadFile(path)
	if err != nil || string(original) != data {
		t.Fatal("source mutation")
	}
	bad := [][]byte{
		append(append([]byte{}, wire...), []byte(" {}")...),
		[]byte(strings.Replace(string(wire), "{", "{\"profileId\":\"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa\",", 1)),
		[]byte(strings.Replace(string(wire), "{", "{\"unknown\":true,", 1)),
		[]byte{0xff},
		make([]byte, maxRustLocalPolicyRequest+1),
	}
	for _, b := range bad {
		if got := reply(b); got.OK || got.Error != "purpose_routes_invalid_policy" || got.YAML != "" {
			t.Fatal("bad request was accepted")
		}
	}
	if err := os.WriteFile(path, []byte(data+"\n"), 0600); err != nil {
		t.Fatal(err)
	}
	if got := reply(wire); got.OK || got.Error != "purpose_routes_source_changed" || got.YAML != "" {
		t.Fatal("stale accepted")
	}
	if err := os.Remove(path); err != nil {
		t.Fatal(err)
	}
	other := filepath.Join(root, "other.yaml")
	if err := os.WriteFile(other, []byte(data), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(other, path); err != nil {
		t.Skip("symlink unavailable")
	}
	if got := reply(wire); got.OK || got.Error != "read" || got.YAML != "" {
		t.Fatal("symlink accepted")
	}
}
