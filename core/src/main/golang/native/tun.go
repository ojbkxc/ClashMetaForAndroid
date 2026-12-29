//go:build android

package main

//#include "bridge.h"
import "C"

import (
	"io"
	"sync"
	"unsafe"

	"github.com/metacubex/mihomo/log"

	"cfa/native/app"
	"cfa/native/tun"
	"cfa/native/tunnel"
)

var rTunLock sync.Mutex
var rTun *remoteTun

type remoteTun struct {
	closer   io.Closer
	callback unsafe.Pointer

	gate *app.TunCallbackGate
}

func (t *remoteTun) markSocket(fd int) bool {
	return t.gate.Protect(func() bool {
		return C.mark_socket(t.callback, C.int(fd)) != 0
	})
}

func (t *remoteTun) querySocketUid(protocol int, source, target string) int {
	return t.gate.QueryUID(func() int {
		return int(C.query_socket_uid(t.callback, C.int(protocol), C.CString(source), C.CString(target)))
	})
}

func (t *remoteTun) verifiedAppOwnerUid(protocol int, source, target, profileID, revision string) int {
	return t.gate.QueryUID(func() int {
		return int(C.verified_app_owner_uid(t.callback, C.int(protocol), C.CString(source), C.CString(target), C.CString(profileID), C.CString(revision)))
	})
}

func (t *remoteTun) close() {
	// Refuse new protection/UID callbacks and drain active JNI invocations
	// before stopping the underlying interface or deleting the global ref.
	// Do not hold a callback lock while the listener tears down.
	t.gate.CloseAndWait()

	if t.closer != nil {
		_ = t.closer.Close()
	}

	app.ApplyTunContext(nil, nil)
	tunnel.InvalidateNodeDelays()
	log.Infoln("[APP] Direct node measurement protection unavailable (TUN stopped)")

	C.release_object(t.callback)
}

//export startTun
func startTun(fd C.int, stack, gateway, portal, dns C.c_string, callback unsafe.Pointer) C.int {
	rTunLock.Lock()
	defer rTunLock.Unlock()

	if rTun != nil {
		rTun.close()
		rTun = nil
	}

	f := int(fd)
	s := C.GoString(stack)
	g := C.GoString(gateway)
	p := C.GoString(portal)
	d := C.GoString(dns)

	remote := &remoteTun{callback: callback, gate: app.NewTunCallbackGate()}

	app.ApplyTunContext(remote.markSocket, remote.querySocketUid, remote.verifiedAppOwnerUid)
	tunnel.InvalidateNodeDelays()

	closer, err := tun.Start(f, s, g, p, d)
	if err != nil {
		remote.close()

		return 1
	}

	remote.closer = closer

	rTun = remote
	log.Infoln("[APP] Direct node measurement protection ready (TUN started)")

	return 0
}

//export stopTun
func stopTun() {
	rTunLock.Lock()
	defer rTunLock.Unlock()

	if rTun != nil {
		rTun.close()
		rTun = nil
	}
}
