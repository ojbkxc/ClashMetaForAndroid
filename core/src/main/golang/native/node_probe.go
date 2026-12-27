//go:build android

package main

//#include "bridge.h"
import "C"

import (
	"sync"
	"unsafe"

	"cfa/native/app"
	"cfa/native/tunnel"
)

var nodeProbeLock sync.Mutex
var physicalProbe *probeCallback

type probeCallback struct {
	mu       sync.RWMutex
	callback unsafe.Pointer
}

func (p *probeCallback) bind(fd int) bool {
	p.mu.RLock()
	defer p.mu.RUnlock()
	return p.callback != nil && C.bind_node_probe_socket(p.callback, C.int(fd)) != 0
}

func (p *probeCallback) close() {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.callback != nil {
		C.release_object(p.callback)
		p.callback = nil
	}
}

//export setNodeProbeNetwork
func setNodeProbeNetwork(callback unsafe.Pointer) {
	nodeProbeLock.Lock()
	defer nodeProbeLock.Unlock()
	app.ApplyNodeProbeNetwork(nil)
	if physicalProbe != nil {
		physicalProbe.close()
		physicalProbe = nil
	}
	if callback != nil {
		physicalProbe = &probeCallback{callback: callback}
		app.ApplyNodeProbeNetwork(physicalProbe.bind)
	}
	tunnel.InvalidateNodeDelays()
}

//export clearNodeProbeNetwork
func clearNodeProbeNetwork() {
	setNodeProbeNetwork(nil)
}
