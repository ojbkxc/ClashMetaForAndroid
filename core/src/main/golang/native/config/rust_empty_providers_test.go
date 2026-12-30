package config

// This fixture executes only the pinned Go parser. No engine installation,
// DNS query, network dial, provider payload fetch, or user configuration.
// The bytes are the same synthetic baseline as the pinned Meow host fixture.
import (
	"crypto/sha256"
	"fmt"
	"reflect"
	"testing"

	mihomo "github.com/metacubex/mihomo/config"
	_ "github.com/metacubex/mihomo/hub/executor" // parser linkname; never call ApplyConfig
)

const emptyProviderStaticFixture = `mode: rule
log-level: info
proxies:
  - name: HY2
    type: hysteria2
    server: 192.0.2.9
    port: 443
    password: synthetic-fixture
    sni: example.invalid
  - name: Any
    type: anytls
    server: 192.0.2.10
    port: 443
    password: synthetic-fixture
    sni: example.invalid
proxy-groups:
  - name: Routes
    type: select
    proxies: [HY2, Any]
rules:
  - DOMAIN-SUFFIX,example.invalid,Routes
  - MATCH,REJECT
strict: true
port: 0
socks-port: 0
mixed-port: 0
tproxy-port: 0
redir-port: 0
allow-lan: false
bind-address: '127.0.0.1'
unified-delay: true
tcp-concurrent: false
health-check-lazy: false
disable-keep-alive: false
keep-alive-idle: 30
keep-alive-interval: 15
profile:
  store-selected: true
  store-fake-ip: false
dns:
  enable: true
  listen: ''
  enhanced-mode: fake-ip
  fake-ip-range: '28.0.0.0/8'
  ipv6: false
  fake-ip-filter: []
  nameserver: ['192.0.2.53']
  default-nameserver: ['198.51.100.53']
  proxy-server-nameserver: ['203.0.113.53']
`

type emptyProviderParseReceipt struct {
	proxies   map[string]string
	providers map[string][]string
	rules     []string
}

func parseEmptyProviderFixture(t *testing.T, text string) emptyProviderParseReceipt {
	t.Helper()
	raw, err := mihomo.UnmarshalRawConfig([]byte(text))
	if err != nil {
		t.Fatal("synthetic profile could not be decoded")
	}
	if len(raw.ProxyProvider) != 0 || len(raw.RuleProvider) != 0 {
		t.Fatal("unexpected provider declaration in fixture")
	}
	// The actual CMFA patchProviders iterates this helper and only
	// resolves provider paths inside its callback. No callback means
	// no provider path, URL, or write is evaluated.
	forEachProviders(raw, func(int, int, string, map[string]any, string) {
		t.Fatal("empty provider mapping reached provider path patch")
	})
	cfg, err := mihomo.ParseRawConfig(raw)
	if err != nil {
		t.Fatal("pinned Go parser rejected synthetic static fixture")
	}
	defer discardUnappliedConfig(cfg)
	rec := emptyProviderParseReceipt{proxies: make(map[string]string), providers: make(map[string][]string)}
	for name, proxy := range cfg.Proxies {
		rec.proxies[name] = proxy.Type().String()
	}
	for name, provider := range cfg.Providers {
		var members []string
		for _, member := range provider.Proxies() {
			members = append(members, member.Name())
		}
		rec.providers[name] = members
	}
	if len(cfg.RuleProviders) != 0 {
		t.Fatal("empty rule providers unexpectedly materialized")
	}
	for _, rule := range cfg.Rules {
		rec.rules = append(rec.rules, fmt.Sprintf("%v:%s:%s", rule.RuleType(), rule.Payload(), rule.Adapter()))
	}
	return rec
}

func TestEmptyProvidersAreEquivalentOnPinnedGoParser(t *testing.T) {
	if got := fmt.Sprintf("%x", sha256.Sum256([]byte(emptyProviderStaticFixture))); got != "c25b9719c18f28404f9e7a2df2d117bbf73699afd5896db913e389793515ad0b" {
		t.Fatal("synthetic Go/Meow source commitment mismatch")
	}
	absent := parseEmptyProviderFixture(t, emptyProviderStaticFixture)
	if absent.proxies["HY2"] == "" || absent.proxies["Any"] == "" || absent.proxies["Routes"] == "" || len(absent.rules) != 2 {
		t.Fatal("synthetic static data was not actually parsed")
	}
	// Mihomo creates its own internal compatible provider(s) for static nodes;
	// compare the actual same parser with and without empty provider maps,
	// rather than falsely claiming there are zero built-in providers.
	for _, suffix := range []string{
		"proxy-providers: {}\n",
		"rule-providers: {}\n",
		"proxy-providers: {}\nrule-providers: {}\n",
	} {
		withEmpty := parseEmptyProviderFixture(t, emptyProviderStaticFixture+suffix)
		if !reflect.DeepEqual(absent, withEmpty) {
			t.Fatal("explicit empty provider mapping changed Go's effective static inventory or rules")
		}
	}
}
