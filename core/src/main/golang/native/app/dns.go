//go:build android

package app

import (
	"strings"

	"github.com/metacubex/mihomo/dns"
)

func UpdateSystemDns(dnsList string) {
	var addr []string
	if len(dnsList) > 0 {
		addr = strings.Split(dnsList, ",")
	}
	dns.UpdateSystemDNS(addr)
}
