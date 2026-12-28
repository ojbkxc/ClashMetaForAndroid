package config

import (
	"errors"
	"reflect"
	"strings"

	"github.com/metacubex/mihomo/config"
)

var errRealityMissingPublicKey = errors.New("VLESS Reality options require a public key")

// Mihomo's RealityOptions.Parse returns nil (no Reality security mode) when
// PublicKey is empty, even when other explicit Reality settings are supplied.
// Reject only that contradictory input; an empty, disabled Reality options
// object is permitted for ordinary TLS, and supplied keys are still validated
// by the upstream parser. Never supply replacement credentials.
func realityMissingPublicKey(proxy map[string]any) bool {
	if proxy["type"] != "vless" {
		return false
	}
	var value func(string) any
	switch fields := proxy["reality-opts"].(type) {
	case map[string]any:
		value = func(key string) any { return fields[key] }
	case map[any]any:
		value = func(key string) any { return fields[key] }
	default:
		return false
	}
	key := value("public-key")
	if key != nil {
		s, ok := key.(string)
		if !ok || strings.TrimSpace(s) != "" {
			return false // Let the upstream decoder validate explicit nonempty input.
		}
	}
	// Short ID accepts weak string input in the core. A nonempty string or
	// nonzero numeric value is explicit intent; do not silently discard it.
	shortID := reflect.ValueOf(value("short-id"))
	switch shortID.Kind() {
	case reflect.String:
		if strings.TrimSpace(shortID.String()) != "" {
			return true
		}
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		if shortID.Int() != 0 {
			return true
		}
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
		if shortID.Uint() != 0 {
			return true
		}
	case reflect.Float32, reflect.Float64:
		if shortID.Float() != 0 {
			return true
		}
	}
	// The core's weak bool decoder permits signed and unsigned integers;
	// nonzero is enabled. Invalid types remain the core's responsibility.
	flag := reflect.ValueOf(value("support-x25519mlkem768"))
	switch flag.Kind() {
	case reflect.Bool:
		return flag.Bool()
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		return flag.Int() != 0
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
		return flag.Uint() != 0
	}
	return false
}

func validateRealityOptions(cfg *config.RawConfig, _ string) error {
	for _, proxy := range cfg.Proxy {
		if realityMissingPublicKey(proxy) {
			return errRealityMissingPublicKey
		}
	}
	for _, provider := range cfg.ProxyProvider {
		switch payload := provider["payload"].(type) {
		case []map[string]any:
			for _, proxy := range payload {
				if realityMissingPublicKey(proxy) {
					return errRealityMissingPublicKey
				}
			}
		case []any:
			for _, item := range payload {
				if proxy, ok := item.(map[string]any); ok && realityMissingPublicKey(proxy) {
					return errRealityMissingPublicKey
				}
			}
		}
	}
	return nil
}
