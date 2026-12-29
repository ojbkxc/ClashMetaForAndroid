//go:build android

package main

//#include "bridge.h"
import "C"

import (
	"unsafe"

	"cfa/native/config"
)

type remoteValidCallback struct {
	callback unsafe.Pointer
}

func (r *remoteValidCallback) reportStatus(json string) {
	C.fetch_report(r.callback, marshalString(json))
}

//export fetchAndValid
func fetchAndValid(callback unsafe.Pointer, path, url C.c_string, force C.int) {
	go func(path, url string, callback unsafe.Pointer) {
		cb := &remoteValidCallback{callback: callback}

		err := config.FetchAndValid(path, url, force != 0, cb.reportStatus)

		C.fetch_complete(callback, marshalString(err))

		C.release_object(callback)
	}(C.GoString(path), C.GoString(url), callback)
}

//export load
func load(completable unsafe.Pointer, path C.c_string) {
	go func(path string) {
		C.complete(completable, marshalString(config.Load(path)))

		C.release_object(completable)
	}(C.GoString(path))
}

//export loadPurposeRoutes
func loadPurposeRoutes(completable unsafe.Pointer, path, policy C.c_string) {
	go func(path, policy string) {
		C.complete(completable, marshalString(config.LoadWithPurposeRoutes(path, policy)))
		C.release_object(completable)
	}(C.GoString(path), C.GoString(policy))
}

//export queryPurposeRoutes
func queryPurposeRoutes() *C.char {
	return C.CString(config.QueryPurposeRoutes())
}

//export queryHomeRegionNames
func queryHomeRegionNames(path C.c_string) *C.char {
	return C.CString(config.HomeRegionNames(C.GoString(path)))
}

//export queryNodeShare
func queryNodeShare(path, group, id C.c_string) *C.char {
	return C.CString(config.QueryNodeShare(C.GoString(path), C.GoString(group), C.GoString(id)))
}

//export exportNodeShare
func exportNodeShare(path, group, id, ticket C.c_string) *C.char {
	return C.CString(config.ExportNodeShare(C.GoString(path), C.GoString(group), C.GoString(id), C.GoString(ticket)))
}

//export queryRustNodeShare
func queryRustNodeShare(path, group, name, profileDigest C.c_string) *C.char {
	return C.CString(config.QueryRustNodeShare(C.GoString(path), C.GoString(group), C.GoString(name), C.GoString(profileDigest)))
}

//export exportRustNodeShare
func exportRustNodeShare(path, group, name, profileDigest, rowDigest C.c_string) *C.char {
	return C.CString(config.ExportRustNodeShare(C.GoString(path), C.GoString(group), C.GoString(name), C.GoString(profileDigest), C.GoString(rowDigest)))
}

//export readOverride
func readOverride(slot C.int) *C.char {
	return C.CString(config.ReadOverride(config.OverrideSlot(slot)))
}

//export writeOverride
func writeOverride(slot C.int, content C.c_string) {
	c := C.GoString(content)

	config.WriteOverride(config.OverrideSlot(slot), c)
}

//export clearOverride
func clearOverride(slot C.int) {
	config.ClearOverride(config.OverrideSlot(slot))
}
