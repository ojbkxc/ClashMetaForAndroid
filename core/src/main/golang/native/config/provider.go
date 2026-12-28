package config

import (
	"io"

	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
)

const (
	PROXIES = "proxies"
	RULES   = "rules"
)

func forEachProviders(rawCfg *config.RawConfig, fun func(index int, total int, key string, provider map[string]any, prefix string)) {
	total := len(rawCfg.ProxyProvider) + len(rawCfg.RuleProvider)
	index := 0

	for k, v := range rawCfg.ProxyProvider {
		fun(index, total, k, v, PROXIES)

		index++
	}

	for k, v := range rawCfg.RuleProvider {
		fun(index, total, k, v, RULES)

		index++
	}
}

// discardUnappliedConfig releases transport clients from a freshly parsed
// configuration which will never be installed. In particular, AnyTLS creates
// a session cleanup routine even before its first dial, and the VLESS/Hy2
// adapters own reusable transport clients. Waiting for their upstream
// finalizers on every subscription validation can retain unnecessary resources
// while the running configuration is serving traffic.
//
// This must never receive an installed (or formerly installed) configuration:
// closing one of those adapters could interrupt a deliberately reused session.
func discardUnappliedConfig(cfg *config.Config) {
	// Parsed static proxies also appear in compatible providers. Deduplicate
	// by adapter instance, not by name, which is only local to a provider.
	// The pinned parser constructs pointer-valued Proxy implementations.
	proxies := make(map[C.Proxy]struct{})
	remember := func(proxy C.Proxy) {
		if proxy == nil {
			return
		}
		switch proxy.Type() {
		case C.AnyTLS, C.Hysteria2, C.Vless:
			proxies[proxy] = struct{}{}
		}
	}
	for _, proxy := range cfg.Proxies {
		remember(proxy)
	}
	for _, provider := range cfg.Providers {
		// Snapshot fallback/inline nodes before stopping the provider itself.
		for _, proxy := range provider.Proxies() {
			remember(proxy)
		}
		if closer, ok := provider.(io.Closer); ok {
			_ = closer.Close()
		}
	}
	for _, provider := range cfg.RuleProviders {
		if closer, ok := provider.(io.Closer); ok {
			_ = closer.Close()
		}
	}
	// Providers do not close their member adapters. Stop the provider's own
	// work before closing these transport clients.
	for proxy := range proxies {
		_ = proxy.Close()
	}
}
