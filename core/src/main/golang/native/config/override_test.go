package config

import (
	"fmt"
	"os"
	"path/filepath"
	"sync"
	"testing"

	"github.com/metacubex/mihomo/config"
)

func TestMalformedOverrideDoesNotPartiallyChangeRouting(t *testing.T) {
	raw := config.DefaultRawConfig()
	raw.Port = 7890
	raw.DNS.Enable = true
	raw.DNS.NameServer = []string{"system://"}
	for _, content := range []string{
		`{"port":0,"dns":{"nameserver":123}}`,
		`{"port":0} {"port":7890}`,
		`null`,
		`{"dns":{"nameserver":["1.1.1.1"]},"port":[]}`,
	} {
		if err := applyOverride(raw, content); err == nil {
			t.Fatalf("accepted invalid override: %s", content)
		}
		if raw.Port != 7890 || !raw.DNS.Enable || len(raw.DNS.NameServer) != 1 || raw.DNS.NameServer[0] != "system://" {
			t.Fatal("partial routing change despite override validation failure")
		}
	}
	if err := applyOverride(raw, `{"port":7891}`); err != nil || raw.Port != 7891 || raw.DNS.NameServer[0] != "system://" {
		t.Fatal("valid port-only override failed or changed DNS")
	}
}

func TestOverrideFileReadWriteIsAtomicAndDoesNotLeakDescriptors(t *testing.T) {
	path := filepath.Join(t.TempDir(), "override.json")
	if err := replaceOverrideFile(path, `{"port":7890}`); err != nil {
		t.Fatal(err)
	}
	var wg sync.WaitGroup
	for worker := 0; worker < 4; worker++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for i := 0; i < 30; i++ {
				if err := replaceOverrideFile(path, fmt.Sprintf(`{"port":%d}`, 7890+i)); err != nil {
					t.Error(err)
					return
				}
				if !isObjectJSON(readOverrideFile(path)) {
					t.Error("read partial override")
					return
				}
			}
		}()
	}
	wg.Wait()
	entries, err := os.ReadDir(filepath.Dir(path))
	if err != nil || len(entries) != 1 {
		t.Fatal("temporary files leaked")
	}
	before, err := os.ReadDir("/proc/self/fd")
	if err != nil {
		return // descriptor counts only available on Linux/Android
	}
	for i := 0; i < 300; i++ {
		readOverrideFile(path)
	}
	after, err := os.ReadDir("/proc/self/fd")
	if err == nil && len(after) > len(before)+2 {
		t.Fatalf("leaked file descriptors: %d -> %d", len(before), len(after))
	}
}

func TestConcurrentSessionOverrideReadsRemainValid(t *testing.T) {
	t.Cleanup(func() { ClearOverride(OverrideSlotSession) })
	var wg sync.WaitGroup
	for worker := 0; worker < 4; worker++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for i := 0; i < 100; i++ {
				WriteOverride(OverrideSlotSession, fmt.Sprintf(`{"port":%d}`, i))
				if !isObjectJSON(ReadOverride(OverrideSlotSession)) {
					t.Error("observed malformed session override")
				}
			}
		}()
	}
	wg.Wait()
}

func TestMalformedSavedOverrideFallsBackWithoutRewriting(t *testing.T) {
	path := filepath.Join(t.TempDir(), "override.json")
	const malformed = `{"dns":{"nameserver":42}}`
	if err := os.WriteFile(path, []byte(malformed), 0600); err != nil {
		t.Fatal(err)
	}
	if got := readOverrideFile(path); got != defaultPersistOverride {
		t.Fatal("invalid typed configuration returned across JNI")
	}
	if data, err := os.ReadFile(path); err != nil || string(data) != malformed {
		t.Fatal("invalid saved override was unexpectedly rewritten")
	}
}
