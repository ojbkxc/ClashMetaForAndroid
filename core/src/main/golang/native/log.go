//go:build android

package main

//#include "bridge.h"
import "C"

import (
	"fmt"
	"strings"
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
		reportPending := func() bool {
			summaryViewMu.Lock()
			defer summaryViewMu.Unlock()
			rows, dropped := logging.DrainNetworkDiagnostics(6)
			if dropped > 0 {
				line := fmt.Sprintf("[APP] NETDIAG v1 kind=buffer protocol=all phase=queue result=dropped count=%d elapsed_ms=0", dropped)
				if status := send(log.INFO.String(), line, time.Now().UnixMilli()); status != 0 {
					logging.RequeueNetworkDiagnostics(rows, dropped)
					return status == 2
				}
			}
			for i, row := range rows {
				if status := send(log.INFO.String(), row.Message, row.TimeMillis); status != 0 {
					logging.RequeueNetworkDiagnostics(rows[i:], 0)
					return status == 2
				}
			}
			return true
		}
		// Transport records are cumulative snapshots, not individual flow
		// logs. Send a small changed subset to avoid flooding the JNI channel.
		last := make(map[string]string)
		var generation uint64
		cursor := 0
		reportTransport := func() bool {
			summaryViewMu.Lock()
			defer summaryViewMu.Unlock()
			if generation != summaryGeneration {
				generation = summaryGeneration
				last = make(map[string]string)
				cursor = 0
			}
			rows := config.SnapshotMobileTransportDiagnostics()
			for seen, sent := 0, 0; seen < len(rows) && sent < 6; seen++ {
				i := cursor % len(rows)
				cursor = (i + 1) % len(rows)
				row := rows[i]
				key, _, _ := strings.Cut(row, " count=")
				if last[key] == row { continue }
				if status := send(log.INFO.String(), row, time.Now().UnixMilli()); status != 0 {
					cursor = i  // retry the not-yet-accepted row
					return status == 2
				}
				last[key] = row
				sent++
			}
			return true
		}

		pendingTick := time.NewTicker(time.Second)
		transportTick := time.NewTicker(5 * time.Second)
		defer pendingTick.Stop()
		defer transportTick.Stop()
		if !reportPending() || !reportTransport() { return }
		for {
			select {
			case msg, ok := <-sub:
				if !ok { return }
				if !logging.ShouldForward(msg.LogLevel, log.Level(), msg.Payload) { continue }
				// Preserve ordinary raw-capture behavior. A full channel must
				// not terminate capture or make a structured row look accepted.
				if status := send(msg.LogLevel.String(), msg.Payload, time.Now().UnixMilli()); status == 1 { return }
			case <-pendingTick.C:
				if !reportPending() { return }
			case <-transportTick.C:
				if !reportTransport() { return }
			}
		}
	}(remote)

	log.Infoln("[APP] Logcat level: %s", log.Level().String())
}
