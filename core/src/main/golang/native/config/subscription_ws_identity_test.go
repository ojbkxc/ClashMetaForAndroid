package config

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/metacubex/mihomo/common/convert"
	"github.com/metacubex/mihomo/config"
)

// Synthetic fixture only. The test validates conversion and installed policy
// identity; it does not contact any endpoints.
const wsIdentityFixture = "vless://11111111-1111-4111-8111-111111111111@fixture.invalid:443?security=tls&type=ws&host=fixture.invalid&path=%2Fws#fixture-vless\n" +
	"trojan://fixture-auth@fixture.invalid:444?security=tls&type=httpupgrade&host=fixture.invalid&path=%2Fup#fixture-trojan"

func legacyWSFixture(t *testing.T) []byte {
	t.Helper()
	// Exercise the exact previous converter entry point before application
	// stabilization. Its internally generated value is migration evidence.
	rows, err := convert.ConvertsV2Ray([]byte(wsIdentityFixture))
	if err != nil || len(rows) != 2 {
		t.Fatal("legacy converter failed on synthetic fixture")
	}
	for _, row := range rows {
		_, ua, ok := generatedWebSocketHeaders(row)
		if !ok || !knownLegacyShareWebSocketUA(ua) {
			t.Fatal("legacy allowlist does not cover pinned converter output")
		}
	}
	body, err := buildImportedProfile(rows)
	if err != nil {
		t.Fatal("legacy synthetic config invalid")
	}
	return body
}

func freshWSFixture(t *testing.T, source []byte) []byte {
	t.Helper()
	out, changed, err := normalizeSubscriptionBytes(source)
	if err != nil || !changed {
		t.Fatal("new synthetic share conversion failed")
	}
	return out
}

func wsIdentityFingerprints(t *testing.T, body []byte, policy *PurposeRoutePolicy) map[string]string {
	t.Helper()
	raw, err := config.UnmarshalRawConfig(body)
	if err != nil {
		t.Fatal("synthetic converted bytes rejected")
	}
	profileLoadLock.Lock()
	cfg, err := parseLocked(raw)
	profileLoadLock.Unlock()
	if err != nil {
		t.Fatal("synthetic converted profile rejected")
	}
	defer discardUnappliedConfig(cfg)
	got := purposeGroupFingerprints(raw, cfg)
	for _, name := range []string{"fixture-vless", "fixture-trojan", importSelector} {
		if got[name] == "" {
			t.Fatal("fixture target unavailable")
		}
	}
	if policy != nil {
		_, err := buildPurposeOverlay(cfg, *policy, got)
		if err != nil {
			t.Fatal("unchanged fixture bindings require reselection")
		}
	}
	return got
}

func TestShareWebSocketStableConversionTenRefreshes(t *testing.T) {
	source := []byte(wsIdentityFixture)
	initial := freshWSFixture(t, source)
	for i := 0; i < 10; i++ {
		input := source
		if i%2 == 0 {
			input = []byte(base64.StdEncoding.EncodeToString(source))
		}
		if got := freshWSFixture(t, input); !bytes.Equal(got, initial) {
			t.Fatal("identical source converted to different bytes")
		}
	}
	doc, ok := decodeConvertedProfileIdentity(initial)
	if !ok {
		t.Fatal("expected canonical converted profile")
	}
	for _, row := range doc.rows {
		_, ua, ok := generatedWebSocketHeaders(row)
		if !ok || ua != stableShareWebSocketUA {
			t.Fatal("new share-link UA did not use fixed application identifier")
		}
	}
}

func TestLegacyShareWebSocketPolicySurvivesTenRefreshes(t *testing.T) {
	previous := legacyWSFixture(t)
	old := wsIdentityFingerprints(t, previous, nil)
	policy := PurposeRoutePolicy{Routes: []PurposeRoute{
		{Purpose: "google", Group: "fixture-vless", Fingerprint: old["fixture-vless"]},
		{Purpose: "streaming", Group: "fixture-trojan", Fingerprint: old["fixture-trojan"]},
		{Purpose: "ai", Group: importSelector, Fingerprint: old[importSelector]},
	}}
	file := filepath.Join(t.TempDir(), "config.yaml")
	for i := 0; i < 10; i++ {
		if err := os.WriteFile(file, previous, 0600); err != nil {
			t.Fatal("stage write failed")
		}
		migrationEvidence := readPreviousConvertedProfile(file)
		if len(migrationEvidence) == 0 {
			t.Fatal("legacy converted profile was not retained")
		}
		input := []byte(wsIdentityFixture)
		if i%2 == 0 {
			input = []byte(base64.RawURLEncoding.EncodeToString(input))
		}
		// Synthetic successful GET body; normalizePrimarySubscription is the real
		// post-fetch staging entry point. No socket or external service needed.
		if err := os.WriteFile(file, input, 0600); err != nil {
			t.Fatal("fixture download write failed")
		}
		if err := normalizePrimarySubscription(file, migrationEvidence); err != nil {
			t.Fatal("refresh normalization rejected unchanged fixture")
		}
		next, err := os.ReadFile(file)
		if err != nil || !bytes.Equal(next, previous) {
			t.Fatal("same-source migration changed previously saved profile bytes")
		}
		wsIdentityFingerprints(t, next, &policy)
		previous = next
	}
}

func TestShareWebSocketIdentityRejectsServerCredentialAndTransportChanges(t *testing.T) {
	old := legacyWSFixture(t)
	oldFP := wsIdentityFingerprints(t, old, nil)
	for _, replacement := range []struct{ before, after string }{
		{"@fixture.invalid:443", "@changed.invalid:443"},
		{"11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222"},
		{"path=%2Fws", "path=%2Fchanged"},
		{"host=fixture.invalid&path=%2Fws", "host=changed.invalid&path=%2Fws"},
	} {
		source := []byte(strings.Replace(wsIdentityFixture, replacement.before, replacement.after, 1))
		next := preserveGeneratedWebSocketUserAgents(source, freshWSFixture(t, source), old)
		got := wsIdentityFingerprints(t, next, nil)
		if got["fixture-vless"] == oldFP["fixture-vless"] || got[importSelector] == oldFP[importSelector] {
			t.Fatal("changed row or containing selector retained stale identity")
		}
		if got["fixture-trojan"] != oldFP["fixture-trojan"] {
			t.Fatal("unchanged sibling fixture lost its prior route identity")
		}
		raw, err := config.UnmarshalRawConfig(next)
		if err != nil {
			t.Fatal("synthetic converted bytes rejected")
		}
		profileLoadLock.Lock()
		cfg, err := parseLocked(raw)
		profileLoadLock.Unlock()
		if err != nil {
			t.Fatal("changed synthetic profile rejected unexpectedly")
		}
		_, err = buildPurposeOverlay(cfg, PurposeRoutePolicy{Routes: []PurposeRoute{
			{Purpose: "google", Group: "fixture-vless", Fingerprint: oldFP["fixture-vless"]},
		}}, got)
		discardUnappliedConfig(cfg)
		if !errors.Is(err, errPurposeReselect) {
			t.Fatal("saved route did not require reconfirmation after real change")
		}
	}
}

func TestShareWebSocketMigrationNeverUsesArbitraryAuthoredHeader(t *testing.T) {
	source := []byte(wsIdentityFixture)
	initial := freshWSFixture(t, source)
	legacy, ok := decodeConvertedProfileIdentity(legacyWSFixture(t))
	if !ok {
		t.Fatal("legacy fixture mismatch")
	}
	headers, _, _ := generatedWebSocketHeaders(legacy.rows[0])
	headers["User-Agent"] = "fixture-authored-header"
	oldWithAuthoredHeader, err := json.Marshal(legacy.document)
	if err != nil {
		t.Fatal("fixture encode failed")
	}
	migrated := preserveGeneratedWebSocketUserAgents(source, initial, oldWithAuthoredHeader)
	result, ok := decodeConvertedProfileIdentity(migrated)
	if !ok {
		t.Fatal("fixture migration invalid")
	}
	_, ua, _ := generatedWebSocketHeaders(result.rows[0])
	if ua != stableShareWebSocketUA {
		t.Fatal("old authored header was copied into a share link")
	}

	// A different subscription is provided no previous bytes, and authored
	// Clash YAML/JSON always keeps its original contents.
	if got := preserveGeneratedWebSocketUserAgents(source, initial, nil); !bytes.Equal(got, initial) {
		t.Fatal("migration crossed an absent prior profile")
	}
	native, changed, err := normalizeSubscriptionBytes(oldWithAuthoredHeader)
	if err != nil || changed || !bytes.Equal(native, oldWithAuthoredHeader) {
		t.Fatal("native authored header changed")
	}
	if got := preserveGeneratedWebSocketUserAgents(oldWithAuthoredHeader, native, initial); !bytes.Equal(got, native) {
		t.Fatal("native authored config was treated as a share feed")
	}
}
