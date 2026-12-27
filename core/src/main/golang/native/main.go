//go:build android

package main

/*
#cgo LDFLAGS: -llog

#include "bridge.h"
*/
import "C"

import (
	"runtime/debug"

	"cfa/native/config"
	"cfa/native/delegate"
	"cfa/native/optimize"
	"cfa/native/tunnel"
)

func main() {
	panic("Stub!")
}

//export coreInit
func coreInit(home, versionName, gitVersion C.c_string, sdkVersion C.int) {
	h := C.GoString(home)
	v := C.GoString(versionName)
	g := C.GoString(gitVersion)
	s := int(sdkVersion)

	delegate.Init(h, v, g, s)

	reset()

	// Favor a soft memory limit over aggressive GC% to reduce CPU/latency jitter
	// during high-throughput Hysteria2/VLESS transfers while preventing mobile OOM.
	debug.SetGCPercent(100)
	debug.SetMemoryLimit(192 << 20)

	// Socket optimizations must be applied before any network activity
	// (UDP buffers, TCP_NODELAY, SO_KEEPALIVE)
	optimize.SetupSocketHook()
}

//export reset
func reset() {
	config.LoadDefault()
	tunnel.ResetStatistic()
	tunnel.CloseAllConnections()

	// hub.ApplyConfig already runs one GC; another synchronous collection
	// on every service start/stop competes with active proxy traffic.
}

var memoryReclaimer optimize.Reclaimer

//export forceGc
func forceGc() {
	// FreeOSMemory performs a GC itself; coalesce concurrent pressure
	// requests without blocking service Binder/UI threads.
	memoryReclaimer.Request(debug.FreeOSMemory)
}
