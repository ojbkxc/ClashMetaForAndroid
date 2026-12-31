package config

import (
	"crypto/sha256"
	"encoding/json"
	"fmt"
	mihomo "github.com/metacubex/mihomo/config"
	_ "github.com/metacubex/mihomo/hub/executor"
	"os"
	"reflect"
	"strings"
	"testing"
)

// Parse-only, never activate synthetic profiles.
func TestStaticSelectIncludeAllOracle(t *testing.T) {
	b, err := os.ReadFile("../../../../../../platform/rust-profile-import/tests/fixtures/static_select_include_all.yaml")
	if err != nil || fmt.Sprintf("%x", sha256.Sum256(b)) != "a44e455dc0540fbf67e51688581ad2fcb957bd9a34f2fa18f4c06e27d61e76b3" {
		t.Fatal("shared synthetic fixture missing or changed")
	}
	source := string(b)
	disjoint := strings.Replace(source, "proxies: [Z]", "proxies: [DIRECT]", 1)
	named := strings.Replace(strings.Replace(source, "proxy-groups:\n", "proxy-groups:\n  - {name: Other, type: select, proxies: [DIRECT]}\n", 1), "proxies: [Z],", "proxies: [Other],", 1)
	for _, c := range []struct {
		name, source string
		all          []string
		now          string
	}{
		{"alias", disjoint, []string{"DIRECT", "A", "B", "Z"}, "DIRECT"},
		{"static flag", strings.Replace(disjoint, "include-all: true", "include-all-proxies: true", 1), []string{"DIRECT", "A", "B", "Z"}, "DIRECT"},
		{"alias precedence", strings.Replace(disjoint, "include-all: true", "include-all: true, include-all-proxies: false", 1), []string{"DIRECT", "A", "B", "Z"}, "DIRECT"},
		{"implicit only", strings.Replace(source, "proxies: [Z], ", "", 1), []string{"A", "B", "Z"}, "A"},
		{"named group", named, []string{"Other", "A", "B", "Z"}, "Other"},
		{"ordinary", strings.Replace(source, ", include-all: true", "", 1), []string{"Z"}, "Z"},
		{"overlap alias", source, []string{"Z", "A", "B", "Z"}, "Z"},
		{"overlap static flag", strings.Replace(source, "include-all: true", "include-all-proxies: true", 1), []string{"Z", "A", "B", "Z"}, "Z"},
		{"filter", strings.Replace(source, "include-all: true", "include-all: true, filter: '^[AB]$'", 1), []string{"Z", "A", "B"}, "Z"},
	} {
		t.Run(c.name, func(t *testing.T) {
			raw, err := mihomo.UnmarshalRawConfig([]byte(c.source))
			if err != nil {
				t.Fatal("synthetic input decode failed")
			}
			if len(raw.ProxyProvider) != 0 || len(raw.RuleProvider) != 0 {
				t.Fatal("unexpected provider")
			}
			cfg, err := mihomo.ParseRawConfig(raw)
			if err != nil {
				t.Fatal("Go parser rejected synthetic fixture")
			}
			defer discardUnappliedConfig(cfg)
			route := cfg.Proxies["Routes"]
			if route == nil {
				t.Fatal("missing selector")
			}
			info, err := route.Adapter().MarshalJSON()
			if err != nil {
				t.Fatal("projection failed")
			}
			var got struct {
				All []string `json:"all"`
				Now string   `json:"now"`
			}
			if json.Unmarshal(info, &got) != nil {
				t.Fatal("projection invalid")
			}
			if !reflect.DeepEqual(got.All, c.all) || got.Now != c.now {
				t.Fatalf("synthetic all=%v now=%q; expected %v %q", got.All, got.Now, c.all, c.now)
			}
		})
	}
}
