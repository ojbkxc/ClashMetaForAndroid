package config

import (
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/metacubex/mihomo/adapter"
	"github.com/metacubex/mihomo/adapter/outbound"
)

func TestExplicitIncompleteRealityOptionsCannotFallBackToOrdinaryTLS(t *testing.T) {
	// Document the pinned constructor behavior: ignored Reality fields
	// would otherwise result in a nil Reality configuration, not an error.
	if reality, err := (outbound.RealityOptions{ShortID: "01"}).Parse(); err != nil || reality != nil {
		t.Fatalf("upstream behavior changed; review guard")
	}
	// The decoder rejects an absent public-key before reaching Parse.
	// An explicitly empty key passes decoding and exercises the fallback.
	proxy, err := adapter.ParseProxy(map[string]any{
		"name": "fixture", "type": "vless", "server": "fixture.invalid", "port": 443,
		"uuid": "11111111-1111-1111-1111-111111111111", "tls": true,
		"reality-opts": map[string]any{"public-key": "", "short-id": "01"},
	}, adapter.WithDialerForAPI(&blockedValidationDialer{}))
	if err != nil {
		t.Fatalf("unexpected error constructing offline VLESS fixture: %v", err)
	}
	defer proxy.Close()
	for _, fixture := range []string{
		"proxies:\n  - {name: fixture, type: vless, server: fixture.invalid, port: 443, uuid: 11111111-1111-1111-1111-111111111111, tls: true, reality-opts: {public-key: '', short-id: '01'}}\n",
		"proxies:\n  - {name: fixture, type: vless, server: fixture.invalid, port: 443, uuid: 11111111-1111-1111-1111-111111111111, tls: true, reality-opts: {short-id: '01'}}\n",
		"proxy-providers:\n  fixture:\n    type: inline\n    payload:\n      - {name: fixture, type: VLESS, server: fixture.invalid, port: 443, uuid: 11111111-1111-1111-1111-111111111111, tls: true, reality-opts: {support-x25519mlkem768: true}}\n",
	} {
		dir := t.TempDir()
		if err := os.WriteFile(filepath.Join(dir, "config.yaml"), []byte(fixture), 0600); err != nil {
			t.Fatal(err)
		}
		if _, err := UnmarshalAndPatch(dir); !errors.Is(err, errRealityMissingPublicKey) {
			t.Fatalf("incomplete Reality selection not rejected: %v", err)
		}
		if err := FetchAndValid(dir, "", false, func(string) {}); !errors.Is(err, errDownloadInvalid) {
			t.Fatal("invalid subscription accepted")
		}
	}
}

func TestRealityOptionGuardDoesNotChangeOtherTransportSettings(t *testing.T) {
	for _, options := range []any{
		nil,
		map[string]any{},
		map[string]any{"public-key": "", "short-id": "", "support-x25519mlkem768": false},
		map[string]any{"short-id": 0, "support-x25519mlkem768": 0},
		map[string]any{"public-key": "configured", "short-id": "01"},
		map[string]any{"public-key": 1, "short-id": "01"}, // malformed key: upstream validates
	} {
		if realityMissingPublicKey(map[string]any{"type": "vless", "reality-opts": options}) {
			t.Fatalf("ordinary TLS or explicit key was intercepted")
		}
	}
	for _, options := range []any{
		map[string]any{"short-id": "01"},
		map[string]any{"short-id": 1},
		map[string]any{"public-key": nil, "support-x25519mlkem768": 1},
		map[any]any{"support-x25519mlkem768": true},
	} {
		if !realityMissingPublicKey(map[string]any{"type": "vless", "reality-opts": options}) {
			t.Fatalf("incomplete Reality configuration accepted")
		}
		if realityMissingPublicKey(map[string]any{"type": "anytls", "reality-opts": options}) {
			t.Fatal("VLESS guard applied to unrelated adapter")
		}
	}
}

func TestRealityContradictoryTLSAndMalformedNames(t *testing.T) {
	for _, name := range []string{"", "fixture.invalid", "例子.invalid", "2001:db8::1"} {
		row := map[string]any{"type": "vless", "servername": name, "reality-opts": map[string]any{"public-key": "fixture"}}
		if err := validateRealityRow(row); err != nil {
			t.Fatal(err)
		}
		row["tls"] = false
		if !errors.Is(validateRealityRow(row), errRealityTLSDisabled) {
			t.Fatal("disabled TLS was not flagged")
		}
	}
	for _, name := range []string{"https://fixture.invalid", "fixture.invalid:443", "fixture invalid", "fixture.invalid\x00"} {
		row := map[string]any{"type": "vless", "sni": name, "reality-opts": map[string]any{"public-key": "fixture"}}
		patchProxyMap(row, "")
		if !errors.Is(validateRealityRow(row), errRealityServerName) {
			t.Fatal("invalid server name accepted")
		}
		if row["servername"] != name {
			t.Fatal("provider name overwritten")
		}
	}
}
