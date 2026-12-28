package config

import (
	"errors"
	"math"
	"os"
	"path/filepath"
	"testing"

	"github.com/metacubex/mihomo/config"
)

func TestAnyTLSPortValidationPreservesValidDecoderInputs(t *testing.T) {
	for _, port := range []any{1, 443, 65535, uint64(443), float64(443), "443", "0x1bb"} {
		if !validAnyTLSPort(port) {
			t.Fatalf("valid decoder input rejected: %v", port)
		}
	}
	for _, port := range []any{nil, 0, -1, 65536, 65979, uint64(math.MaxUint64), 443.5, math.Inf(1), math.NaN(), "", "65536", "443.5", true} {
		if validAnyTLSPort(port) {
			t.Fatalf("malformed port accepted: %v", port)
		}
	}
}

func TestAnyTLSPortRejectsWrappedEndpointBeforeImport(t *testing.T) {
	for _, fixture := range []string{
		"proxies:\n  - {name: fixture, type: anytls, server: fixture.invalid, port: 65979, password: fixture}\n",
		"proxy-providers:\n  fixture:\n    type: inline\n    payload:\n      - {name: fixture, type: ANYTLS, server: fixture.invalid, port: -1, password: fixture}\n",
	} {
		dir := t.TempDir()
		if err := os.WriteFile(filepath.Join(dir, "config.yaml"), []byte(fixture), 0600); err != nil {
			t.Fatal(err)
		}
		if _, err := UnmarshalAndPatch(dir); !errors.Is(err, errAnyTLSPort) {
			t.Fatalf("expected port failure, got %v", err)
		}
		if err := FetchAndValid(dir, "", false, func(string) {}); !errors.Is(err, errDownloadInvalid) {
			t.Fatalf("invalid transport imported: %v", err)
		}
	}

	// Hy2 explicitly supports a port list without a primary port, while
	// VLESS follows the upstream decoder/constructor without this uint16 cast.
	raw := &config.RawConfig{Proxy: []map[string]any{
		{"type": "hysteria2", "ports": "443"},
		{"type": "vless", "port": 443},
	}}
	if err := validateAnyTLSPorts(raw, ""); err != nil {
		t.Fatal("AnyTLS endpoint guard affected another protocol")
	}
}
