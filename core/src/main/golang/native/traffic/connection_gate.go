package traffic

import (
	"sync"
	"sync/atomic"
)

// This only records which native initialization path completed. It is NOT
// VPN/profile readiness; the service must still verify a live GO owner.
type connectionReadGate struct {
	enabled atomic.Bool
}

func (g *connectionReadGate) read(snapshot func() string) (result string, ok bool) {
	if !g.enabled.Load() {
		return "", false
	}
	// Never leak an arbitrary native panic (possibly carrying connection
	// metadata) across JNI. Unavailable is distinct from an empty live set.
	defer func() {
		if recover() != nil {
			result, ok = "", false
		}
	}()
	raw := snapshot()
	if !g.enabled.Load() || len(raw) == 0 || len(raw) > connectionByteLimit {
		return "", false
	}
	return raw, true
}

var goConnectionReader connectionReadGate
var connectionInitMu sync.Mutex

// SetGoConnectionDetailsEnabled is called only by the native core
// initialization entry points. Rust's import-only path explicitly disables it.
func SetGoConnectionDetailsEnabled(enabled bool) {
	connectionInitMu.Lock()
	defer connectionInitMu.Unlock()
	if enabled {
		goConnectionReader.enabled.Store(true)
		goHistoryReader.set(true)
	} else {
		goHistoryReader.set(false)
		goConnectionReader.enabled.Store(false)
	}
}

// ReadGoConnectionDetails is the only connection-details path used by JNI.
func ReadGoConnectionDetails() (string, bool) {
	return goConnectionReader.read(ConnectionSnapshot)
}
