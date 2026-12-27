package config

import (
	"crypto/sha256"
	"encoding/json"
	"net"
	"net/url"
	"path/filepath"
	"strconv"
	"strings"
	"unicode"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	MC "github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	MT "github.com/metacubex/mihomo/tunnel"
)

// No credentials or source rows are retained in this registry. Only exact
// parsed instance identity, local row digest and load generation are retained.
type shareEntry struct {
	name string
	proxy C.Proxy
	digest [32]byte
}

var nodeShares = struct {
	path string
	generation uint64
	entries map[string]shareEntry
}{}

func shareAdapterID(proxy C.Proxy) string {
	if proxy == nil { return "" }
	if a, ok := proxy.Adapter().(interface{ Id() string }); ok {
		id := a.Id()
		if len(id) == 36 { return id }
	}
	return ""
}

func shareRowDigest(row map[string]any) [32]byte {
	encoded, err := json.Marshal(row)
	if err != nil { return [32]byte{} }
	return sha256.Sum256(encoded)
}

// Must be called with profileLoadLock held, after the actual configuration
// is applied. Dynamic/inline providers and duplicate names are not registered.
func publishNodeShares(path string, raw *MC.RawConfig, parsed *MC.Config) {
	nodeShares.generation++
	nodeShares.path = ""
	nodeShares.entries = nil
	if raw == nil || parsed == nil || raw.GlobalClientFingerprint != "" { return }
	nodeShares.path = filepath.Clean(path)
	nodeShares.entries = make(map[string]shareEntry)
	names := make(map[string]int)
	for _, row := range raw.Proxy {
		name, _ := row["name"].(string)
		names[name]++
	}
	for _, row := range raw.Proxy {
		name, _ := row["name"].(string)
		if names[name] != 1 || name == "" { continue }
		p := parsed.Proxies[name]
		if p == nil || p.ProxyInfo().ProviderName != "" || MT.Proxies()[name] != p { continue }
		if _, group := p.Adapter().(outboundgroup.ProxyGroup); group { continue }
		id := shareAdapterID(p)
		if id == "" { continue }
		// No URI is generated on ordinary profile load; capability checks are
		// evaluated only after an explicit long-press on a known adapter.
		digest := shareRowDigest(row)
		if digest == [32]byte{} { continue }
		nodeShares.entries[id] = shareEntry{name, p, digest}
	}
}

func currentShareRow(path, group, id string) (map[string]any, bool) {
	// Called under profileLoadLock, and the Android ProfileProcessor lock
	// serializes file edits. Local File profile ownership is enforced in service.
	if filepath.Clean(path) != nodeShares.path || len(id) != 36 { return nil, false }
	entry, ok := nodeShares.entries[id]
	if !ok || MT.Proxies()[entry.name] != entry.proxy { return nil, false }
	parent := MT.Proxies()[group]
	if parent == nil { return nil,false }
	g, ok := parent.Adapter().(outboundgroup.ProxyGroup)
	if !ok { return nil,false }
	count := 0
	for _, proxy := range g.Proxies() {
		if proxy == entry.proxy && shareAdapterID(proxy) == id { count++ }
	}
	if count != 1 { return nil,false }
	raw, err := UnmarshalAndPatch(path)
	if err != nil || raw.GlobalClientFingerprint != "" { return nil,false }
	var row map[string]any
	for _, candidate := range raw.Proxy {
		if name, _ := candidate["name"].(string); name == entry.name {
			if row != nil { return nil,false }
			row = candidate
		}
	}
	if row == nil || shareRowDigest(row) != entry.digest { return nil,false }
	return row,true
}

func QueryNodeShare(path, group, id string) string {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	row, ok := currentShareRow(path,group,id)
	if !ok { return "" }
	if _, ok := encodeNodeURI(row); !ok { return "" }
	return strconv.FormatUint(nodeShares.generation, 10)
}

func ExportNodeShare(path, group, id, ticket string) string {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	if ticket == "" || ticket != strconv.FormatUint(nodeShares.generation,10) { return "" }
	row, ok := currentShareRow(path,group,id)
	if !ok { return "" }
	uri, ok := encodeNodeURI(row)
	if !ok { return "" }
	return uri
}

func safeShareText(s string) bool {
	return len(s) <= 1024 && !strings.ContainsFunc(s, unicode.IsControl)
}

// URI support is deliberately a narrow lossless subset. Unknown keys,
// chained dialers, custom certificates, TLS insecurity and complex transports
// are rejected rather than silently stripped. A recipient must use a client
// with the corresponding URI standard.
func encodeNodeURI(row map[string]any) (string, bool) {
	kind, _ := row["type"].(string)
	allowed := map[string]bool{"name":true,"type":true,"server":true,"port":true,"skip-cert-verify":true}
	extra := []string{}
	switch kind {
	case "hysteria2":
		extra = []string{"password","sni","obfs","obfs-password","alpn","fingerprint","up","down"}
	case "anytls":
		extra = []string{"password","sni","fingerprint","udp"}
	case "vless":
		extra = []string{"uuid","network","tls","udp","xudp","client-fingerprint","servername","flow","encryption","alpn","reality-opts"}
	default: return "",false
	}
	for _, k := range extra { allowed[k]=true }
	for k := range row { if !allowed[k] { return "",false } }
	if v, exists := row["skip-cert-verify"]; exists && v != false { return "",false }
	str := func(k string) (string,bool) {
		v, exists := row[k]
		if !exists { return "",true }
		s, ok := v.(string)
		return s, ok && safeShareText(s)
	}
	name, ok := str("name"); if !ok || name=="" { return "",false }
	host, ok := str("server"); if !ok || host=="" || strings.ContainsAny(host," /?#@%\\") { return "",false }
	if net.ParseIP(host)==nil {
		for _, c := range host {
			if !(c=='.'||c=='-'||c>='a'&&c<='z'||c>='A'&&c<='Z'||c>='0'&&c<='9') { return "",false }
		}
	}
	var port int
	switch value := row["port"].(type) {
	case int: port=value
	case int64: if value>=1 && value<=65535 { port=int(value) }
	case string: port,_=strconv.Atoi(value)
	default: return "",false
	}
	if port < 1 || port > 65535 { return "",false }
	uri := url.URL{Scheme:kind, Host:net.JoinHostPort(host,strconv.Itoa(port)),Fragment:"Shared node"}
	q := url.Values{}
	set := func(field,key string) bool {
		value, ok := str(field)
		if ok && value!="" { q.Set(key,value) }
		return ok
	}
	alpn := func() bool {
		raw,exists:=row["alpn"]; if !exists{return true}
		var vals []string
		switch value:=raw.(type) {
		case []string: vals=value
		case []any: for _, item:= range value { s,ok:=item.(string);if !ok{return false};vals=append(vals,s) }
		default:return false
		}
		if len(vals)==0 { return false } // nil and explicitly empty ALPN differ.
		for _,v:=range vals {if v==""||strings.Contains(v,",")||!safeShareText(v){return false}}
		q.Set("alpn",strings.Join(vals,","))
		return true
	}
	switch kind {
	case "hysteria2","anytls":
		password, ok := str("password"); if !ok || password=="" { return "",false }
		uri.User=url.User(password)
		if !set("sni","sni") { return "",false }
		if kind=="anytls" {
			// The pinned URI parser always enables UDP; do not silently change it.
			if row["udp"]!=true || !set("fingerprint","hpkp") {return "",false}
		} else {
			obfs,ok:=str("obfs"); if !ok || (obfs!=""&&obfs!="salamander"){return "",false}
			obfsPass,ok:=str("obfs-password");if !ok || (obfs=="salamander")!=(obfsPass!=""){return "",false}
			if !set("obfs","obfs")||!set("obfs-password","obfs-password")||!set("fingerprint","pinSHA256")||!set("up","up")||!set("down","down")||!alpn(){return "",false}
		}
	case "vless":
		auth,ok:=str("uuid");if !ok||len(auth)!=36{return "",false}
		for i,c:=range auth { if i==8||i==13||i==18||i==23 {if c!='-'{return "",false}} else if !(c>='0'&&c<='9'||c>='a'&&c<='f'||c>='A'&&c<='F'){return "",false} }
		network,ok:=str("network");if !ok||network!="tcp"||row["udp"]!=true{return "",false}
		uri.User=url.User(auth)
		q.Set("type","tcp")
		if row["xudp"]!=true {return "",false}
		q.Set("packetEncoding","xudp")
		if row["tls"]!=true {return "",false} // TLS only in the initial contract.
		fp,ok:=str("client-fingerprint"); if !ok||fp==""{return "",false}
		q.Set("security","tls");q.Set("fp",fp)
		flow,ok:=str("flow");if !ok||(flow!=""&&flow!="xtls-rprx-vision"){return "",false}
		encryption,ok:=str("encryption");if !ok||(encryption!=""&&encryption!="none"){return "",false}
		if !set("servername","sni")||!set("flow","flow")||!set("encryption","encryption")||!alpn(){return "",false}
		if value,exists:=row["reality-opts"];exists {
			opts,ok:=value.(map[string]any);if !ok{return "",false}
			for k:=range opts{if k!="public-key"&&k!="short-id"{return "",false}}
			pbk,ok:=opts["public-key"].(string);if !ok||pbk==""||!safeShareText(pbk){return "",false}
			sid,ok:=opts["short-id"].(string);if !ok||!safeShareText(sid){return "",false}
			q.Set("security","reality");q.Set("pbk",pbk);q.Set("sid",sid)
		}
	}
	uri.RawQuery=q.Encode()
	result:=uri.String()
	return result,len(result)<=1800
}
