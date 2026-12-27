package config

import (
	"net/url"
	"reflect"
	"testing"
	"github.com/metacubex/mihomo/common/convert"
)

func TestNodeShareURISyntheticRoundTrip(t *testing.T) {
	cases := []map[string]any{
		{"name":"Private label", "type":"hysteria2", "server":"2001:db8::1", "port":443, "password":"fixture:@/密", "sni":"example.test", "obfs":"salamander", "obfs-password":"fixture+&?", "alpn":[]string{"h3"}, "up":"10 Mbps"},
		{"name":"Local", "type":"anytls", "server":"example.test", "port":8443, "password":"fixture:@#", "sni":"example.test", "udp":true},
		{"name":"Local", "type":"vless", "server":"example.test", "port":443, "uuid":"00000000-0000-4000-8000-000000000001", "network":"tcp","udp":true,"xudp":true,"tls":true,"client-fingerprint":"chrome","servername":"example.test","flow":"xtls-rprx-vision","encryption":"none","reality-opts":map[string]any{"public-key":"fixture-key","short-id":"1234"}},
	}
	for _, source := range cases {
		link,ok:=encodeNodeURI(source)
		if !ok {t.Fatalf("fixture unsupported: %s",source["type"])}
		parsed,err:=url.Parse(link)
		if err!=nil||parsed.Fragment!="Shared node"{t.Fatal("bad URI or private name exposed")}
		// Only invented fixture credentials are passed to the pinned converter:
		// its error paths may print input URLs, so never use it on real exports.
		nodes,err:=convert.ConvertsV2Ray([]byte(link))
		if err!=nil||len(nodes)!=1{t.Fatal("fixture conversion failed")}
		row:=nodes[0]
		for key,want:=range source {
			if key=="name" {continue}
			if key=="port" { if row[key] != parsed.Port(){t.Fatal("port changed")};continue }
			if !reflect.DeepEqual(row[key],want){t.Fatalf("fixture changed field %s (%s)",key,source["type"])}
		}
	}
}

func TestNodeShareRejectsLossyOrSensitiveFields(t *testing.T) {
	base:=map[string]any{"name":"Local", "type":"anytls","server":"example.test","port":443,"password":"fixture","udp":true}
	for _, key:=range []string{"dialer-proxy","private-key","certificate","headers","url","token","subscription","idle-session-timeout","alpn","provider"} {
		base[key]="fixture"
		if _,ok:=encodeNodeURI(base);ok{t.Fatalf("accepted unsafe or lossy field %s",key)}
		delete(base,key)
	}
	base["udp"]=false
	if _,ok:=encodeNodeURI(base);ok{t.Fatal("changed UDP enabled state")}
	base["udp"]=true
	base["skip-cert-verify"]=true
	if _,ok:=encodeNodeURI(base);ok{t.Fatal("exported insecure TLS setting")}
}

func TestNodeShareGenerationClearsAllOldEntries(t *testing.T) {
	before:=nodeShares.generation
	publishNodeShares("",nil,nil)
	if nodeShares.generation!=before+1||len(nodeShares.entries)!=0||nodeShares.path!=""{t.Fatal("stale entries retained after reset")}
}
