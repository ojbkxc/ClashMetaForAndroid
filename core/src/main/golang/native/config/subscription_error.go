package config

import (
	"errors"
	"fmt"
	"strings"
)

// Only these protocol names and fixed reason codes may cross the bridge.
// Never interpolate source names, URLs, raw parser errors or credentials.
type subscriptionRowError struct {
	index    int
	protocol string
	reason   string
	cause    error
}

func safeProtocol(value any) string {
	s, _ := value.(string)
	switch strings.ToLower(s) {
	case "hy2", "hysteria2":
		return "hysteria2"
	case "shadowsocks", "ss":
		return "ss"
	case "shadowsocksr", "ssr":
		return "ssr"
	case "socks", "socks5":
		return "socks5"
	case "vmess", "vless", "anytls", "trojan", "hysteria", "tuic", "http":
		return strings.ToLower(s)
	default:
		return "unknown"
	}
}
func rowFailure(index int, protocol any, reason string, cause error) error {
	if index < 1 || index > maxShareSubscriptionNodes {
		return errDownloadInvalid
	}
	switch reason {
	case "missing-auth", "missing-reality-key", "invalid-reality", "invalid-endpoint", "invalid-parameters", "unsupported-format":
	default:
		reason = "invalid-parameters"
	}
	return &subscriptionRowError{index, safeProtocol(protocol), reason, cause}
}
func (e *subscriptionRowError) Error() string {
	return fmt.Sprintf("subscription:node:%d:%s:%s", e.index, e.protocol, e.reason)
}
func (e *subscriptionRowError) Is(target error) bool {
	return target == errDownloadInvalid || (e.cause != nil && errors.Is(e.cause, target))
}

// Preserve only known structured node errors from the core's raw parsing path.
func safeSubscriptionError(err error) error {
	var node *subscriptionRowError
	if errors.As(err, &node) {
		return node
	}
	return errDownloadInvalid
}
