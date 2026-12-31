package config

import (
	"crypto/sha256"
	"fmt"
	"os"
	"path/filepath"
	"testing"

	"github.com/metacubex/mihomo/component/geodata"
	MC "github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	_ "github.com/metacubex/mihomo/hub/executor" // parser linkname; no ApplyConfig
)

// Exact parser/matcher only. The Go resolver's generic TXT path does not
// apply fallback-domain filtering; do not compare it to the Meow TXT probe.
func TestPinnedGoFallbackGeositeFixture(t *testing.T) {
	if os.Getenv("CMFA_FALLBACK_GEOSITE_FIXTURE") != "1" {
		t.Skip("explicit isolated fixture only")
	}
	home := t.TempDir()
	previousHome := C.Path.HomeDir()
	C.SetHomeDir(home)
	defer C.SetHomeDir(previousHome)
	previousURL := geodata.GeoSiteUrl()
	geodata.SetGeoSiteUrl("invalid-scheme://offline")
	defer geodata.SetGeoSiteUrl(previousURL)
	blob, err := os.ReadFile(os.Getenv("FIXTURE_GEOSITE"))
	if err != nil || len(blob) != 73 || fmt.Sprintf("%x", sha256.Sum256(blob)) != "5857a1788359e00c20684cf372472947d6e1c7e48c3d8e97132d1c59ce389a15" {
		t.Fatal("synthetic GeoSite fixture missing or changed")
	}
	if err = os.WriteFile(filepath.Join(home, "GeoSite.dat"), blob, 0600); err != nil {
		t.Fatal(err)
	}
	// Verify local CN sentinel before the parser could attempt a data download.
	if err = geodata.Verify(C.GeositeName); err != nil {
		t.Fatal(err)
	}
	yaml, err := os.ReadFile(os.Getenv("FIXTURE_YAML"))
	if err != nil || len(yaml) != 291 || fmt.Sprintf("%x", sha256.Sum256(yaml)) != "c7ed941abc4890d9c6e6966748a5baeeedbb0420b61c33f329dcc18a8c4980cc" {
		t.Fatal("synthetic DNS fixture missing or changed")
	}
	cfg, err := MC.Parse(yaml)
	if err != nil {
		t.Fatal(err)
	}
	hit := func(s string) bool {
		for _, matcher := range cfg.DNS.FallbackDomainFilter {
			if matcher.MatchDomain(s) {
				return true
			}
		}
		return false
	}
	for _, name := range []string{"literal.invalid", "geo.invalid", "sub.geo.invalid", "exact.invalid"} {
		if !hit(name) {
			t.Fatalf("missing fallback matcher %s", name)
		}
	}
	for _, name := range []string{"sub.exact.invalid", "notgeo.invalid"} {
		if hit(name) {
			t.Fatalf("unexpected fallback matcher %s", name)
		}
	}
}
