package config

import (
	"errors"
	"os"
	"path/filepath"
	"testing"
)

func TestLoadProfileReturnsOnlySafeParseAndFileErrors(t *testing.T) {
	dir := t.TempDir()
	if err := Load(dir); err != errDownloadStorage {
		t.Fatal("missing profile did not return a safe storage code")
	}
	for _, profile := range []string{
		"ipv6: fixture-value-that-cannot-be-a-bool\n",
		"proxies:\n  - {type: unknown-fixture, name: private-label}\n",
	} {
		if err := os.WriteFile(filepath.Join(dir, "config.yaml"), []byte(profile), 0600); err != nil {
			t.Fatal(err)
		}
		if err := Load(dir); err != errDownloadInvalid {
			t.Fatal("profile load exposed a raw parser error")
		}
	}
}

// Exercise the JNI entry point, not just the HTTP policy helper. These inputs must
// fail before making any network request, even with a previously cached provider.
func TestFetchAndValidateRejectsUnencryptedSourceAndCachedProvider(t *testing.T) {
	dir := t.TempDir()
	config := filepath.Join(dir, "config.yaml")
	const fixture = "proxy-providers:\n  fixture:\n    type: http\n    url: http://remote.invalid/p?token=fixture\n    path: known\n"
	if err := os.WriteFile(config, []byte(fixture), 0600); err != nil {
		t.Fatal(err)
	}
	if err := FetchAndValid(dir, "http://remote.invalid/s?token=fixture", true, func(string) {}); !errors.Is(err, errDownloadTLS) {
		t.Fatalf("insecure source was not rejected with a safe error")
	}
	if data, err := os.ReadFile(config); err != nil || string(data) != fixture {
		t.Fatal("insecure update altered previous file")
	}
	if err := os.MkdirAll(filepath.Join(dir, "providers"), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "providers", "known"), []byte("proxies: []"), 0600); err != nil {
		t.Fatal(err)
	}
	if err := FetchAndValid(dir, "", false, func(string) {}); !errors.Is(err, errDownloadTLS) {
		t.Fatalf("insecure provider was not rejected (%v)", err)
	}
}
