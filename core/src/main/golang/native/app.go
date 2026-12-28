//go:build android

package main

//#include "bridge.h"
import "C"

import (
	"errors"
	"unsafe"

	"cfa/native/app"
	"cfa/native/config"
	"cfa/native/tunnel"

	"github.com/metacubex/mihomo/component/iface"
	"github.com/metacubex/mihomo/dns"
	"github.com/metacubex/mihomo/log"
)

func openRemoteContent(url string) (int, error) {
	u := C.CString(url)
	e := (*C.char)(C.malloc(1024))

	log.Debugln("Open remote content")

	defer C.free(unsafe.Pointer(e))

	fd := C.open_content(u, e, 1024)

	if fd < 0 {
		return -1, errors.New(C.GoString(e))
	}

	return int(fd), nil
}

//export notifyDnsChanged
func notifyDnsChanged(dnsList C.c_string, resetConnections C.int) {
	servers := C.GoString(dnsList)
	if resetConnections != 0 {
		resetNetwork(&servers)
	} else {
		app.UpdateSystemDns(servers)
		dns.FlushCacheWithDefaultResolver()
	}
}

//export notifyNetworkChanged
func notifyNetworkChanged() {
	resetNetwork(nil)
}

// nil keeps the current DNS servers. An empty list explicitly clears them.
func resetNetwork(servers *string) {
	// The Android network observer serializes runtime ownership and waits for this
	// JNI call before publishing the new physical path. A detached goroutine could
	// instead close traffic that belongs to the successor runtime.
	resetTransports := config.PrepareTransportReset()
	tunnel.ResetNetworkConnections(func() {
		tunnel.InvalidateNodeDelays()
		log.Infoln("[APP] primary network changed, flushing interface cache and resetting connections")
		if servers != nil {
			app.UpdateSystemDns(*servers)
		}
		iface.FlushCache()
		dns.FlushCacheWithDefaultResolver()
		resetTransports()
	})
}

//export notifyInstalledAppsChanged
func notifyInstalledAppsChanged(uids C.c_string) {
	u := C.GoString(uids)

	app.NotifyInstallAppsChanged(u)
}

//export notifyTimeZoneChanged
func notifyTimeZoneChanged(name C.c_string, offset C.int) {
	app.NotifyTimeZoneChanged(C.GoString(name), int(offset))
}

//export queryConfiguration
func queryConfiguration() *C.char {
	response := &struct{}{}

	return marshalJson(&response)
}

func init() {
	app.ApplyContentContext(openRemoteContent)
}
