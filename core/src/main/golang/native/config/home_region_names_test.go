package config

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func TestHomeRegionNamesStaticAndPrivate(t *testing.T) {
	got, ok := homeRegionNames([]byte(`proxies:
- {name: '日本1', type: vless, uuid: 'secret-fixture'}
- {name: '美国洛杉矶1', type: hysteria2, password: 'secret-fixture'}
- {name: '香港', type: anytls, password: 'secret-fixture'}
- {name: 'DIRECT 香港', type: direct}
proxy-providers: {remote: {url: 'https://example.test/?token=secret-fixture'}}
proxy-groups: [{name: '台湾', type: select, proxies: ['日本1']}]
`))
	if !ok || !reflect.DeepEqual(got, []string{"日本1", "美国洛杉矶1", "香港"}) {
		t.Fatal("static metadata wrong")
	}
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "config.yaml"), []byte(`{"proxies":[{"name":"Japan","type":"ss","password":"secret-fixture"}]}`), 0600); err != nil {
		t.Fatal(err)
	}
	if out := HomeRegionNames(dir); out != `["Japan"]` || strings.Contains(out, "secret") {
		t.Fatal("private name projection invalid")
	}
	if err := os.Rename(filepath.Join(dir, "config.yaml"), filepath.Join(dir, "fixture.yaml")); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("fixture.yaml", filepath.Join(dir, "config.yaml")); err != nil {
		t.Fatal(err)
	}
	if HomeRegionNames(dir) != "" {
		t.Fatal("followed symlink")
	}
}
func TestHomeRegionNamesUnknownAndBounds(t *testing.T) {
	for _, in := range []string{
		"proxies: []\nproxies: []", "proxies: []\n---\n{}", "proxies: &x [{name: JP, type: ss}]\nother: *x", "proxies: [{name: JP, type: ss}, {name: JP, type: vless}]", "proxies: [{name: 1, type: ss}]", "proxies: [{name: JP, type: ss, port: 1, port: 2}]", "proxies:\n- {name: " + strings.Repeat("x", 513) + ", type: ss}",
	} {
		if _, ok := homeRegionNames([]byte(in)); ok {
			t.Fatal("accepted malformed/ambiguous metadata")
		}
	}
	empty, ok := homeRegionNames([]byte("proxy-providers: {unknown: {type: http, url: 'https://example.test'}}"))
	if !ok || len(empty) != 0 {
		t.Fatal("provider labels fabricated")
	}
}
