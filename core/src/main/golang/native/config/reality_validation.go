package config

import (
	"errors"
	"net/netip"
	"reflect"
	"strings"
	"unicode"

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
	opts := coreImportField(proxy, "reality-opts")
	switch opts.(type) {
	case map[string]any, map[any]any:
	default:
		return false
	}
	value := func(key string) any { return coreImportField(opts, key) }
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

var errRealityServerName = errors.New("invalid VLESS Reality server name")
var errRealityTLSDisabled = errors.New("VLESS Reality requires TLS")

func validateRealityRow(proxy map[string]any) error {
	if realityMissingPublicKey(proxy) {
		return errRealityMissingPublicKey
	}
	publicKey, _ := coreImportField(coreImportField(proxy, "reality-opts"), "public-key").(string)
	if proxy["type"] != "vless" || strings.TrimSpace(publicKey) == "" {
		return nil
	}
	if enabled, ok := coreImportField(proxy, "tls").(bool); ok && !enabled {
		return errRealityTLSDisabled
	}
	// Preserve an absent name (upstream host fallback), international names and
	// literal IPs. A URL or host:port in the SNI field cannot be repaired by
	// guessing another server. Keep names out of exported errors.
	name, ok := coreImportField(proxy, "servername").(string)
	if !ok || name == "" {
		return nil
	}
	if _, err := netip.ParseAddr(name); err == nil {
		return nil
	}
	if strings.ContainsAny(name, "/:?#@\\") || strings.IndexFunc(name, func(c rune) bool { return unicode.IsControl(c) || unicode.IsSpace(c) }) >= 0 {
		return errRealityServerName
	}
	return nil
}

func validateRealityOptions(cfg *config.RawConfig, _ string) error {
	for i, proxy := range cfg.Proxy {
		if err := validateRealityRow(proxy); err != nil {
			return realityRowFailure(i+1, proxy, err)
		}
	}
	for _, provider := range cfg.ProxyProvider {
		switch payload := provider["payload"].(type) {
		case []map[string]any:
			for i, proxy := range payload {
				if err := validateRealityRow(proxy); err != nil {
					return realityRowFailure(i+1, proxy, err)
				}
			}
		case []any:
			for i, item := range payload {
				if proxy, ok := item.(map[string]any); ok {
					if err := validateRealityRow(proxy); err != nil {
						return realityRowFailure(i+1, proxy, err)
					}
				}
			}
		}
	}
	return nil
}

func realityRowFailure(index int, proxy map[string]any, err error) error {
	reason := "invalid-reality"
	if errors.Is(err, errRealityMissingPublicKey) {
		reason = "missing-reality-key"
	}
	return rowFailure(index, proxy["type"], reason, err)
}
