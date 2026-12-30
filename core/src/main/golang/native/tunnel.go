//go:build android

package main

//#include "bridge.h"
import "C"

import (
	"encoding/json"
	"unsafe"

	"cfa/native/app"
	"cfa/native/config"
	"cfa/native/traffic"
	"cfa/native/tunnel"
)

//export queryTunnelState
func queryTunnelState() *C.char {
	mode := tunnel.QueryMode()

	response := &struct {
		Mode string `json:"mode"`
	}{mode}

	return marshalJson(response)
}

//export queryNow
func queryNow(upload, download *C.uint64_t) {
	up, down := tunnel.Now()

	*upload = C.uint64_t(up)
	*download = C.uint64_t(down)
}

//export queryTotal
func queryTotal(upload, download *C.uint64_t) {
	up, down := tunnel.Total()

	*upload = C.uint64_t(up)
	*download = C.uint64_t(down)
}

//export queryActiveTrafficSnapshot
func queryActiveTrafficSnapshot() *C.char {
	return C.CString(traffic.RankingSnapshot())
}

//export queryGoRankingHistoryCombined
func queryGoRankingHistoryCombined(profile C.c_string, generation C.uint64_t) *C.char {
	raw, ok := config.TryReadGoRankingHistoryCombined(C.GoString(profile), uint64(generation))
	if !ok {
		return nil
	}
	return C.CString(raw)
}

//export queryActiveConnectionSnapshot
func queryActiveConnectionSnapshot() *C.char {
	raw, ok := traffic.ReadGoConnectionDetails()
	if !ok {
		return nil
	}
	return C.CString(raw)
}

//export queryGroupNames
func queryGroupNames(excludeNotSelectable C.int) *C.char {
	return marshalJson(tunnel.QueryProxyGroupNames(excludeNotSelectable != 0))
}

//export queryGroup
func queryGroup(name C.c_string, sortMode C.c_string) *C.char {
	n := C.GoString(name)
	s := C.GoString(sortMode)

	mode := tunnel.Default

	switch s {
	case "Title":
		mode = tunnel.Title
	case "Delay":
		mode = tunnel.Delay
	}

	response := tunnel.QueryProxyGroup(n, mode, app.SubtitlePattern())

	if response == nil {
		return nil
	}

	return marshalJson(response)
}

//export queryProxyGroupSelections
func queryProxyGroupSelections(parent, namesJSON C.c_string) *C.char {
	var names []string
	if err := json.Unmarshal([]byte(C.GoString(namesJSON)), &names); err != nil {
		return marshalJson([]string{})
	}
	return marshalJson(tunnel.QueryProxyGroupSelections(C.GoString(parent), names))
}

//export querySelectedHomeProxy
func querySelectedHomeProxy(group C.c_string) *C.char {
	response := tunnel.QuerySelectedHomeProxy(C.GoString(group))
	if response == nil {
		return nil
	}
	return marshalJson(response)
}

//export healthCheck
func healthCheck(completable unsafe.Pointer, name C.c_string) {
	go func(name string) {
		err := tunnel.HealthCheck(name)

		C.complete(completable, marshalString(err))
		C.release_object(completable)
	}(C.GoString(name))
}

//export retestNode
func retestNode(completable unsafe.Pointer, name, id C.c_string, combined C.int) {
	go func(group, id string) {
		var err error
		if combined != 0 && id == "" {
			err = tunnel.MeasureQuickTest(group)
		} else {
			err = tunnel.MeasureNodeDelays(group, id)
		}
		C.complete(completable, marshalString(err))
		C.release_object(completable)
	}(C.GoString(name), C.GoString(id))
}

//export healthCheckAll
func healthCheckAll() {
	go tunnel.HealthCheckAll()
}

//export patchSelector
func patchSelector(selector, name C.c_string) C.int {
	s := C.GoString(selector)
	n := C.GoString(name)

	if tunnel.PatchSelector(s, n) {
		return 1
	}

	return 0
}

//export queryProviders
func queryProviders() *C.char {
	return marshalJson(tunnel.QueryProviders())
}

//export updateProvider
func updateProvider(completable unsafe.Pointer, pType C.c_string, name C.c_string) {
	go func(pType, name string) {
		C.complete(completable, marshalString(tunnel.UpdateProvider(pType, name)))

		C.release_object(completable)
	}(C.GoString(pType), C.GoString(name))
}

//export suspend
func suspend(suspended C.int) {
	tunnel.Suspend(suspended != 0)
}
