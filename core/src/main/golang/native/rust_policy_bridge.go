//go:build android

package main

//#include <stdlib.h>
import "C"

import (
	"cfa/native/config"
	"unsafe"
)

//export prepareRustLocalPolicy
func prepareRustLocalPolicy(path unsafe.Pointer, pathLen C.int, request unsafe.Pointer, requestLen C.int) *C.char {
	if path == nil || request == nil || pathLen <= 0 || pathLen > 4096 || requestLen <= 0 || requestLen > (384<<10) {
		return nil
	}
	p := C.GoBytes(path, pathLen)
	q := C.GoBytes(request, requestLen)
	defer func() {
		for i := range p {
			p[i] = 0
		}
		for i := range q {
			q[i] = 0
		}
	}()
	response := config.RustLocalPolicyWire(string(p), q)
	if len(response) > (16 << 20) {
		return nil
	}
	return C.CString(response)
}
