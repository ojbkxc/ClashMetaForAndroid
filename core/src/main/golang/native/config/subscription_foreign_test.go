package config

import (
	"bytes"
	"encoding/base64"
	"os"
	"path/filepath"
	"strings"
	"testing"

	MC "github.com/metacubex/mihomo/config"
)

func TestForeignNodeExportsThroughStaging(t *testing.T) {
	const ss = `{"remarks":"fixture","server":"ss.example.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"}`
	const sing = `{"outbounds":[
		{"type":"shadowsocks","tag":"SS","server":"ss.example.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"},
		{"type":"vmess","tag":"VMess","server":"vm.example.invalid","server_port":443,"uuid":"11111111-1111-4111-8111-111111111111","security":"auto","alter_id":0,"tls":{"enabled":true,"server_name":"vm.example.invalid"},"transport":{"type":"ws","path":"/fixture","headers":{"Host":"vm.example.invalid"}}},
		{"type":"vless","tag":"VLESS","server":"vl.example.invalid","server_port":443,"uuid":"11111111-1111-4111-8111-111111111111","tls":{"enabled":true,"server_name":"vl.example.invalid"},"transport":{"type":"grpc","service_name":"fixture"}},
		{"type":"trojan","server":"tr.example.invalid","server_port":443,"password":"fixture","tls":{"enabled":true}},
		{"type":"hysteria2","server":"hy.example.invalid","server_port":443,"password":"fixture","tls":{"enabled":true}},
		{"type":"anytls","server":"at.example.invalid","server_port":443,"password":"fixture","tls":{"enabled":true}},
		{"type":"tuic","server":"tu.example.invalid","server_port":443,"uuid":"11111111-1111-4111-8111-111111111111","password":"fixture","tls":{"enabled":true}},
		{"type":"http","server":"http.example.invalid","server_port":443,"username":"fixture","password":"fixture","tls":{"enabled":true}},
		{"type":"socks","server":"socks.example.invalid","server_port":1080,"version":"5"}
	]}`
	const xray = `{"outbounds":[
		{"protocol":"vmess","tag":"VMess","settings":{"vnext":[{"address":"vm.example.invalid","port":443,"users":[{"id":"11111111-1111-4111-8111-111111111111","alterId":0,"security":"auto"}]}]},"streamSettings":{"network":"ws","security":"tls","tlsSettings":{"serverName":"vm.example.invalid"},"wsSettings":{"path":"/fixture"}}},
		{"protocol":"vless","tag":"VLESS","settings":{"vnext":[{"address":"vl.example.invalid","port":443,"users":[{"id":"11111111-1111-4111-8111-111111111111","encryption":"none"}]}]},"streamSettings":{"security":"tls"}},
		{"protocol":"shadowsocks","settings":{"servers":[{"address":"ss.example.invalid","port":443,"method":"aes-128-gcm","password":"fixture"}]}},
		{"protocol":"trojan","settings":{"servers":[{"address":"tr.example.invalid","port":443,"password":"fixture"}]},"streamSettings":{"security":"tls"}},
		{"protocol":"socks","settings":{"servers":[{"address":"socks.example.invalid","port":1080,"users":[{"user":"fixture","pass":"fixture"}]}]}},
		{"protocol":"http","settings":{"servers":[{"address":"http.example.invalid","port":8080}]}}
	]}`
	for _, tc := range []struct {
		name, data string
		n          int
	}{
		{"sip008", `{"version":1,"servers":[` + ss + `],"bytes_remaining":1024}`, 1},
		{"outline-single", ss, 1}, {"legacy-ss-array", "[" + ss + "]", 1},
		{"sing-box", sing, 9}, {"xray", xray, 6},
	} {
		t.Run(tc.name, func(t *testing.T) {
			for _, data := range []string{tc.data, base64.StdEncoding.EncodeToString([]byte(tc.data))} {
				dir := t.TempDir()
				path := filepath.Join(dir, "config.yaml")
				if err := os.WriteFile(path, []byte(data), 0600); err != nil {
					t.Fatal(err)
				}
				if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
					t.Fatalf("staging rejected synthetic %s fixture: %v", tc.name, err)
				}
				out, err := os.ReadFile(path)
				if err != nil {
					t.Fatal(err)
				}
				raw, err := MC.UnmarshalRawConfig(out)
				if err != nil || len(raw.Proxy) != tc.n {
					t.Fatal("incorrect proxy count")
				}
				if tc.name == "sing-box" {
					ws, ok := raw.Proxy[1]["ws-opts"].(map[string]any)
					if !ok || ws["path"] != "/fixture" || raw.Proxy[1]["servername"] != "vm.example.invalid" || raw.Proxy[1]["skip-cert-verify"] != false {
						t.Fatal("TLS/transport not preserved")
					}
				}
			}
		})
	}
}

func TestForeignRejectPolicyLossAndUnknownSettings(t *testing.T) {
	const node = `{"type":"shadowsocks","server":"ss.example.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"}`
	for _, data := range []string{
		`{"outbounds":[` + node + `],"route":{"final":"direct"}}`,
		`{"outbounds":[` + node + `,{"type":"unknown","server":"x.invalid"}]}`,
		`{"outbounds":[{"type":"shadowsocks","server":"x.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture","detour":"another"}]}`,
		`{"type":"shadowsocks","server":"x.invalid","server":"other.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"}`,
		`{"version":1,"servers":[{"server":"x.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture","plugin":"unknown"}]}`,
		`{"version":2,"servers":[{"server":"x.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"}]}`,
		`{"type":"vless","server":"x.invalid","server_port":443,"uuid":"11111111-1111-4111-8111-111111111111","tls":{"enabled":false}}`,
		`{"type":"trojan","server":"x.invalid","server_port":443,"password":"fixture","tls":{"enabled":true,"certificate_path":"/private"}}`,
		`{"protocol":"shadowsocks","settings":{"servers":[{"address":"x.invalid","port":443,"method":"aes-128-gcm","password":"fixture"}]},"streamSettings":{"security":"tls"}}`,
		`{"type":"shadowsocks","server":"x.invalid","server_port":443.1,"method":"aes-128-gcm","password":"fixture"}`,
	} {
		if _, changed, err := normalizeSubscriptionBytes([]byte(data)); err == nil || changed {
			t.Fatal("unsupported or ambiguous JSON accepted")
		}
	}
}

func TestForeignTextAndModernXray(t *testing.T) {
	cases := []struct {
		data string
		n    int
	}{
		{`[Proxy]
Node A = ss, ss.example.invalid, 443, encrypt-method=aes-128-gcm, password=fixture, udp-relay=true
Node B = trojan, tr.example.invalid, 443, password=fixture, sni=tr.example.invalid
Node C = vmess, vm.example.invalid, 443, username=11111111-1111-4111-8111-111111111111, tls=true
`, 3},
		{`[server_local]
shadowsocks=ss.example.invalid:443, method=aes-128-gcm, password=fixture, udp-relay=true, tag=Node A
trojan=tr.example.invalid:443, password=fixture, over-tls=true, tls-host=tr.example.invalid, tls-verification=true, tag=Node B
vmess=vm.example.invalid:443, method=aes-128-gcm, password=11111111-1111-4111-8111-111111111111, obfs=over-tls, tag=Node C
`, 3},
		{`[Proxy]
Loon SS = Shadowsocks,ss.example.invalid,443,aes-128-gcm," fixture,password ",udp=true,block-quic=false
Loon Trojan = Trojan,tr.example.invalid,443,"fixture",transport=tcp,udp=false
`, 2},
		{`{"remarks":"fixture","outbounds":[{"protocol":"shadowsocks","settings":{"address":"ss.example.invalid","port":443,"method":"aes-128-gcm","password":"fixture","level":0}}]}`, 1},
		{`[{"remarks":"first","outbounds":[{"protocol":"vmess","settings":{"address":"vm.example.invalid","port":443,"id":"11111111-1111-4111-8111-111111111111","security":"auto","experiments":"","level":0}}]},{"remarks":"second","outbounds":[{"protocol":"vless","settings":{"address":"vl.example.invalid","port":443,"id":"11111111-1111-4111-8111-111111111111","encryption":"none","level":0},"streamSettings":{"security":"tls"}}]}]`, 2},
	}
	for _, tc := range cases {
		for _, data := range []string{tc.data, base64.RawURLEncoding.EncodeToString([]byte(tc.data))} {
			dir := t.TempDir()
			if err := os.WriteFile(filepath.Join(dir, "config.yaml"), []byte(data), 0600); err != nil {
				t.Fatal(err)
			}
			if err := FetchAndValid(dir, "", false, func(string) {}); err != nil {
				t.Fatalf("staging failed: %v", err)
			}
			got, err := os.ReadFile(filepath.Join(dir, "config.yaml"))
			if err != nil {
				t.Fatal(err)
			}
			config, err := MC.UnmarshalRawConfig(got)
			if err != nil || len(config.Proxy) != tc.n {
				t.Fatal("wrong number of nodes")
			}
			if strings.Contains(tc.data, "Loon SS") && config.Proxy[0]["password"] != " fixture,password " {
				t.Fatal("Loon quoted password changed")
			}
			if len(config.ProxyGroup) != 1 || len(config.Rule) != 1 || config.Rule[0] != "MATCH,PROXY" {
				t.Fatal("unexpected node-only policy")
			}
		}
	}
	for _, data := range []string{
		"[Proxy]\nNode = ss, ss.example.invalid, 443, encrypt-method=aes-128-gcm, password=fixture\n[Rule]\nFINAL,DIRECT",
		"[server_local]\nshadowsocks=ss.example.invalid:443, method=aes-128-gcm, password=fixture, obfs=custom",
		"[Proxy]\nNode = ss, ss.example.invalid, 443, encrypt-method=aes-128-gcm, password=fixture, password=other",
		"[Proxy]\nNode = https, ss.example.invalid, 443, tls=false",
		"[Proxy]\nNode = ss, [ss.example.invalid, 443, encrypt-method=aes-128-gcm, password=fixture",
		"[Proxy]\nNode = Shadowsocks,ss.example.invalid,443,aes-128-gcm,fixture,udp=true",
		"[Proxy]\nNode = Shadowsocks,ss.example.invalid,443,aes-128-gcm,\"unterminated",
	} {
		if _, changed, err := normalizeSubscriptionBytes([]byte(data)); err == nil || changed {
			t.Fatal("unsupported text accepted")
		}
	}
}

func TestForeignDetectionBoundsAndLegacyPreservation(t *testing.T) {
	for _, s := range []string{`{"error":"expired"}`, `{"mode":"rule","rules":["MATCH,DIRECT"]}`} {
		raw := []byte(s)
		out, changed, err := normalizeSubscriptionBytes(raw)
		if err != nil || changed || !bytes.Equal(raw, out) {
			t.Fatal("unrelated JSON unexpectedly changed")
		}
	}
	uri := []byte("ss://aes-128-gcm:fixture@ss.example.invalid:443#label=ss,foo")
	if _, changed, err := normalizeSubscriptionBytes(uri); err != nil || !changed {
		t.Fatal("share URI misidentified")
	}
	const n = `{"type":"shadowsocks","server":"fixture.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"}`
	for _, s := range []string{
		"[" + strings.Repeat(n+",", 4096) + n + "]",
		`{"type":"shadowsocks","server":"fixture.invalid","\u0073erver":"changed.invalid","server_port":443,"method":"aes-128-gcm","password":"fixture"}`,
		`{"type":"trojan","server":"fixture.invalid","server_port":443,"password":"fixture","tls":{"enabled":true,"alpn":["\ud800"]}}`,
		`{"outbounds":[` + n + `],"deep":` + strings.Repeat("[", 33) + "0" + strings.Repeat("]", 33) + "}",
		"ss://aes-128-gcm:fixture@ss.example.invalid:443?plugin=unknown#node",
	} {
		if _, changed, err := normalizeSubscriptionBytes([]byte(s)); err == nil || changed {
			t.Fatal("lossy/over-limit input accepted")
		}
	}
}
