//go:build android

package app

import (
	"strings"

	"cfa/native/logging"

	"github.com/metacubex/mihomo/dns"
)

func UpdateSystemDns(dnsList string) {
	var addr []string
	if len(dnsList) > 0 {
		addr = strings.Split(dnsList, ",")
	}
	observeDNSOperation(dnsSystemUpdate, len(addr), func() { dns.UpdateSystemDNS(addr) }, publishDNSDiagnostic)
}

// The upstream function launches asynchronous cache and connection work.
// Its return is a dispatch receipt, not a cache invalidation barrier.
func DispatchDNSReset() {
	observeDNSOperation(dnsResetDispatch, 1, dns.FlushCacheWithDefaultResolver, publishDNSDiagnostic)
}

func publishDNSDiagnostic(message string) {
	logging.RecordNetworkDiagnostic(message)
}
