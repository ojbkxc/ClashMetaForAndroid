//go:build android

package main

//#include "bridge.h"
import "C"

import (
	"sync"
	"time"
	"unsafe"

	"cfa/native/config"
	"cfa/native/logging"

	"github.com/metacubex/mihomo/log"
)

type message struct {
	Level   string `json:"level"`
	Message string `json:"message"`
	Time    int64  `json:"time"`
}

func init() {
	go func() {
		sub := log.Subscribe()
		defer log.UnSubscribe(sub)

		for msg := range sub {
			// Avoid allocating/copying discarded debug messages into Android logcat.
			// The visible diagnostic capture uses the same existing level policy.
			if !logging.ShouldForward(msg.LogLevel, log.Level(), msg.Payload) {
				continue
			}
			cPayload := C.CString(logging.AndroidMessage(msg.Payload))

			switch msg.LogLevel {
			case log.INFO:
				C.log_info(cPayload)
			case log.ERROR:
				C.log_error(cPayload)
			case log.WARNING:
				C.log_warn(cPayload)
			case log.DEBUG:
				C.log_debug(cPayload)
			case log.SILENT:
				C.log_verbose(cPayload)
			}
		}
	}()
}

// Only explicit capture reads summaries; this lock separates clear from
// sending an old row. Producers use their own bounded queue/counter locks.
var summaryViewMu sync.Mutex
var summaryGeneration uint64

//export clearNetworkDiagnostics
func clearNetworkDiagnostics() {
	summaryViewMu.Lock()
	defer summaryViewMu.Unlock()
	logging.ClearNetworkDiagnostics()
	config.ClearMobileTransportDiagnostics()
	summaryGeneration++
}

//export subscribeLogcat
func subscribeLogcat(remote unsafe.Pointer) {
	go func(remote unsafe.Pointer) {
		sub := log.Subscribe()
		defer log.UnSubscribe(sub)
		defer C.release_object(remote)

		// Kotlin callback status: 0 accepted, 1 closed, 2 temporarily full.
		send := func(level, payload string, when int64) int {
			rMsg := &message{Level: level, Message: logging.AndroidMessage(payload), Time: when}
			return int(C.logcat_received(remote, marshalJson(rMsg)))
		}
		var view logging.CaptureDiagnostics
		reportDiagnostics := func() bool {
			summaryViewMu.Lock()
			defer summaryViewMu.Unlock()
			return view.Pump(summaryGeneration, time.Now(), config.SnapshotMobileTransportDiagnostics, func(row logging.NetworkDiagnostic) int {
				return send(log.INFO.String(), row.Message, row.TimeMillis)
			})
		}

		diagnosticTick := time.NewTicker(logging.CaptureDiagnosticInterval)
		defer diagnosticTick.Stop()
		if !reportDiagnostics() { return }
		for {
			select {
			case msg, ok := <-sub:
				if !ok { return }
				if !logging.ShouldForward(msg.LogLevel, log.Level(), msg.Payload) { continue }
				// Preserve ordinary raw-capture behavior. A full channel must
				// not terminate capture or make a structured row look accepted.
				switch send(msg.LogLevel.String(), msg.Payload, time.Now().UnixMilli()) {
				case 1:
					return
				case 2:
					summaryViewMu.Lock()
					view.NoteRawDrop(summaryGeneration)
					summaryViewMu.Unlock()
				}
			case <-diagnosticTick.C:
				if !reportDiagnostics() { return }
			}
		}
	}(remote)

	log.Infoln("[APP] Logcat level: %s", log.Level().String())
}
