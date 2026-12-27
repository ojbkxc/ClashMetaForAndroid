package app

import (
	"sync"
	"testing"
)

func TestInstalledUIDSnapshotPublication(t *testing.T) {
	NotifyInstallAppsChanged("101:old,102:other")
	t.Cleanup(func() { NotifyInstallAppsChanged("") })
	old := installedAppsUid.Load()
	if QueryAppByUid(101) != "old" || QueryAppByUid(102) != "other" {
		t.Fatal("missing initial mapping")
	}
	NotifyInstallAppsChanged("101:new,bad:ignored,102:invalid:extra")
	if QueryAppByUid(101) != "new" || QueryAppByUid(102) != "" {
		t.Fatal("replacement retained old or malformed entries")
	}
	if (*old)[101] != "old" || (*old)[102] != "other" {
		t.Fatal("published previous map was mutated")
	}
	// The race detector can exercise refreshes against hot-path readers.
	var wg sync.WaitGroup
	wg.Add(2)
	go func() {
		defer wg.Done()
		for i := 0; i < 1000; i++ {
			NotifyInstallAppsChanged("101:a,102:a")
			NotifyInstallAppsChanged("101:b,102:b")
		}
	}()
	go func() {
		defer wg.Done()
		for i := 0; i < 2000; i++ {
			snapshot := installedAppsUid.Load()
			a, b := (*snapshot)[101], (*snapshot)[102]
			// The initial snapshot may be observed before the writer starts.
			if a == "new" && b == "" {
				continue
			}
			if a != b || (a != "a" && a != "b") {
				t.Errorf("partially published map: %q %q", a, b)
				return
			}
			_ = QueryAppByUid(101)
		}
	}()
	wg.Wait()
}
