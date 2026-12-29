package config

import (
	"errors"
	"math"
	"reflect"
	"strconv"

	"github.com/metacubex/mihomo/config"
)

var errAnyTLSPort = errors.New("invalid AnyTLS server port")

// Mihomo's decoder accepts weak integer input, and AnyTLS converts the
// decoded int to uint16 when constructing its remote address. Without a
// range/integrality check, an invalid port can become a different endpoint.
// Reject malformed inputs rather than rewriting valid provider settings.
func validAnyTLSPort(raw any) bool {
	v := reflect.ValueOf(raw)
	switch v.Kind() {
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		n := v.Int()
		return n >= 1 && n <= 65535
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
		n := v.Uint()
		return n >= 1 && n <= 65535
	case reflect.Float32, reflect.Float64:
		n := v.Float()
		return n >= 1 && n <= 65535 && math.Trunc(n) == n
	case reflect.String:
		// Same integer string syntax as Mihomo's decoder.
		n, err := strconv.ParseInt(v.String(), 0, 64)
		return err == nil && n >= 1 && n <= 65535
	default:
		return false
	}
}

func validateAnyTLSPorts(cfg *config.RawConfig, _ string) error {
	check := func(proxy map[string]any) error {
		// Called after patchProxies canonicalizes the type. The error
		// deliberately contains neither the node name nor its credentials.
		if proxy["type"] == "anytls" && !validAnyTLSPort(proxy["port"]) {
			return errAnyTLSPort
		}
		return nil
	}
	for i, proxy := range cfg.Proxy {
		if err := check(proxy); err != nil {
			return rowFailure(i+1, "anytls", "invalid-endpoint", err)
		}
	}
	for _, provider := range cfg.ProxyProvider {
		switch payload := provider["payload"].(type) {
		case []map[string]any:
			for i, proxy := range payload {
				if err := check(proxy); err != nil {
					return rowFailure(i+1, "anytls", "invalid-endpoint", err)
				}
			}
		case []any:
			for i, item := range payload {
				if proxy, ok := item.(map[string]any); ok {
					if err := check(proxy); err != nil {
						return rowFailure(i+1, "anytls", "invalid-endpoint", err)
					}
				}
			}
		}
	}
	return nil
}
