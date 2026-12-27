package config

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"sync"

	"github.com/metacubex/mihomo/config"
	"github.com/metacubex/mihomo/constant"
	"github.com/metacubex/mihomo/log"
)

type OverrideSlot int

const (
	OverrideSlotPersist OverrideSlot = iota
	OverrideSlotSession
)

const defaultPersistOverride = `{}`
const defaultSessionOverride = `{}`

var overrideLock sync.RWMutex
var sessionOverride = defaultSessionOverride

func overridePersistPath() string {
	return constant.Path.Resolve("override.json")
}

func readOverrideFile(path string) string {
	// ReadFile closes its descriptor on every path. Profile reload and mode switching
	// must not exhaust the same process descriptor budget used by the proxy dialer.
	buf, err := os.ReadFile(path)
	if err != nil || !validOverride(string(buf)) {
		return defaultPersistOverride
	}
	return string(buf)
}

func isObjectJSON(content string) bool {
	return strings.HasPrefix(strings.TrimSpace(content), "{") && json.Valid([]byte(content))
}

func validOverride(content string) bool {
	return isObjectJSON(content) && json.Unmarshal([]byte(content), new(config.RawConfig)) == nil
}

func replaceOverrideFile(path, content string) error {
	f, err := os.CreateTemp(filepath.Dir(path), ".override-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	_, writeErr := f.WriteString(content)
	if writeErr == nil {
		writeErr = f.Sync()
	}
	closeErr := f.Close()
	if writeErr != nil {
		return writeErr
	}
	if closeErr != nil {
		return closeErr
	}
	// Readers never see a truncated previous configuration, even across processes.
	return os.Rename(f.Name(), path)
}

func ReadOverride(slot OverrideSlot) string {
	overrideLock.RLock()
	defer overrideLock.RUnlock()
	switch slot {
	case OverrideSlotPersist:
		return readOverrideFile(overridePersistPath())
	case OverrideSlotSession:
		return sessionOverride
	}
	return ""
}

func WriteOverride(slot OverrideSlot, content string) {
	if !validOverride(content) {
		log.Warnln("Ignored invalid configuration override")
		return
	}
	overrideLock.Lock()
	defer overrideLock.Unlock()
	switch slot {
	case OverrideSlotPersist:
		if err := replaceOverrideFile(overridePersistPath(), content); err != nil {
			// The old file remains valid. Never log the configuration or its credentials.
			log.Warnln("Could not save configuration override")
		}
	case OverrideSlotSession:
		sessionOverride = content
	}
}

func ClearOverride(slot OverrideSlot) {
	overrideLock.Lock()
	defer overrideLock.Unlock()
	switch slot {
	case OverrideSlotPersist:
		if err := os.Remove(overridePersistPath()); err != nil && !os.IsNotExist(err) {
			log.Warnln("Could not clear configuration override")
		}
	case OverrideSlotSession:
		sessionOverride = defaultSessionOverride
	}
}
