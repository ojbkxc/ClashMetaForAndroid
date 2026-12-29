package config

import (
	"bytes"
	"encoding/json"
	"io"
	"strconv"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"
)

// Translate node exports, not an arbitrary foreign application's configuration.
// Routing, chained outbounds, DNS, credentials and unrecognized transport
// options must never be silently stripped. Fail the whole staged import.

func allowedForeign(m map[string]any, keys string) bool {
	for k := range m {
		if !strings.Contains(" "+keys+" ", " "+k+" ") || k == "" || strings.ContainsRune(k, ' ') {
			return false
		}
	}
	return true
}

// JSON maps normally overwrite repeated keys. Reject duplicate fields and
// bound nesting before interpreting a foreign document.
func readForeignValue(d *json.Decoder, depth int, budget *int) (any, bool) {
	(*budget)--
	if depth > 32 || *budget < 0 {
		return nil, false
	}
	t, err := d.Token()
	if err != nil {
		return nil, false
	}
	switch t {
	case json.Delim('{'):
		m := map[string]any{}
		for d.More() {
			if len(m) >= maxShareSubscriptionNodes {
				return nil, false
			}
			(*budget)--
			k, err := d.Token()
			name, ok := k.(string)
			if err != nil || !ok || strings.ContainsRune(name, '\ufffd') {
				return nil, false
			}
			if _, exists := m[name]; exists {
				return nil, false
			}
			v, ok := readForeignValue(d, depth+1, budget)
			if !ok {
				return nil, false
			}
			m[name] = v
		}
		end, err := d.Token()
		return m, err == nil && end == json.Delim('}')
	case json.Delim('['):
		var a []any
		for d.More() {
			if len(a) >= maxShareSubscriptionNodes {
				return nil, false
			}
			v, ok := readForeignValue(d, depth+1, budget)
			if !ok {
				return nil, false
			}
			a = append(a, v)
		}
		end, err := d.Token()
		return a, err == nil && end == json.Delim(']')
	default:
		if str, ok := t.(string); ok && strings.ContainsRune(str, '\ufffd') {
			return nil, false
		}
		return t, true
	}
}

type fields struct {
	m  map[string]any
	ok bool
}

func checkedFields(v any, allowed string) *fields {
	m, ok := v.(map[string]any)
	return &fields{m, ok && allowedForeign(m, allowed)}
}
func (f *fields) str(k string, required bool) string {
	v, exists := f.m[k]
	if !exists && !required {
		return ""
	}
	s, ok := v.(string)
	f.ok = f.ok && ok && (!required || s != "") && !strings.ContainsFunc(s, unicode.IsControl) && !strings.ContainsRune(s, '\ufffd')
	return s
}
func (f *fields) bool(k string, fallback bool) bool {
	v, exists := f.m[k]
	if !exists {
		return fallback
	}
	b, ok := v.(bool)
	f.ok = f.ok && ok
	return b
}
func (f *fields) integer(k string, fallback, min, max int) int {
	v, exists := f.m[k]
	if !exists {
		return fallback
	}
	n, ok := v.(float64)
	if !ok || n < float64(min) || n > float64(max) || n != float64(int(n)) {
		f.ok = false
		return fallback
	}
	return int(n)
}
func (f *fields) array(k string) []any {
	a, ok := f.m[k].([]any)
	f.ok = f.ok && ok && len(a) > 0 && len(a) <= maxShareSubscriptionNodes
	return a
}
func (f *fields) optionalStrings(k string, dst map[string]any, to string) {
	if v, exists := f.m[k]; exists {
		a, ok := v.([]any)
		f.ok = f.ok && ok
		for _, item := range a {
			s, ok := item.(string)
			f.ok = f.ok && ok && s != "" && !strings.ContainsFunc(s, unicode.IsControl)
		}
		dst[to] = a
	}
}
func copyString(f *fields, dst map[string]any, from, to string, required bool) {
	if s := f.str(from, required); s != "" {
		dst[to] = s
	}
}
func foreignEndpoint(f *fields, hostKey, portKey, name, typ string) map[string]any {
	host := f.str(hostKey, true)
	port := f.integer(portKey, 0, 1, 65535)
	f.ok = f.ok && host != "" && !strings.ContainsAny(host, " /?#@") && port > 0
	return map[string]any{"name": name, "type": typ, "server": host, "port": port}
}

func convertSIP008(v any) (map[string]any, bool) {
	f := checkedFields(v, "id remarks name server server_port method password plugin plugin_opts bytes_used bytes_remaining")
	name := f.str("remarks", false)
	secondary := f.str("name", false)
	if name == "" {
		name = secondary
	}
	r := foreignEndpoint(f, "server", "server_port", name, "ss")
	copyString(f, r, "method", "cipher", true)
	copyString(f, r, "password", "password", true)
	// Arbitrary plugin option languages do not map one-to-one. Never
	// reinterpret a plugin protected connection as plain Shadowsocks.
	f.ok = f.ok && f.str("plugin", false) == "" && f.str("plugin_opts", false) == ""
	r["udp"] = true
	return r, f.ok
}

func foreignTLS(f *fields, row map[string]any, v any, xray bool) bool {
	typ := row["type"].(string)
	key := "sni"
	if typ == "vmess" || typ == "vless" {
		key = "servername"
	}
	if xray {
		t := checkedFields(v, "serverName allowInsecure alpn fingerprint")
		copyString(t, row, "serverName", key, false)
		if row[key] == "FromMitM" {
			t.ok = false
		}
		row["skip-cert-verify"] = t.bool("allowInsecure", false)
		t.optionalStrings("alpn", row, "alpn")
		if typ == "http" && (t.m["alpn"] != nil || t.m["fingerprint"] != nil) {
			t.ok = false
		}
		copyString(t, row, "fingerprint", "client-fingerprint", false)
		f.ok = f.ok && t.ok
		return true
	}
	t := checkedFields(v, "enabled server_name insecure alpn utls reality")
	enabled := t.bool("enabled", false)
	// Disabled TLS with authored TLS settings is ambiguous.
	if !enabled && len(t.m) > 1 {
		t.ok = false
	}
	if enabled {
		copyString(t, row, "server_name", key, false)
		// sing-box verifies its endpoint name when server_name is omitted;
		// Mihomo WS otherwise uses the HTTP Host instead. Preserve the
		// original certificate identity, never substitute a new name.
		if (typ == "vmess" || typ == "vless") && row[key] == nil {
			row[key] = row["server"]
		}
		row["skip-cert-verify"] = t.bool("insecure", false)
		t.optionalStrings("alpn", row, "alpn")
		if typ == "http" && (t.m["alpn"] != nil || t.m["utls"] != nil || t.m["reality"] != nil) {
			t.ok = false
		}
		if v, exists := t.m["utls"]; exists {
			u := checkedFields(v, "enabled fingerprint")
			if u.bool("enabled", false) {
				if typ != "vmess" && typ != "vless" && typ != "trojan" && typ != "anytls" {
					u.ok = false
				}
				copyString(u, row, "fingerprint", "client-fingerprint", true)
			} else if u.m["fingerprint"] != nil {
				u.ok = false
			}
			t.ok = t.ok && u.ok
		}
		if v, exists := t.m["reality"]; exists {
			reality := checkedFields(v, "enabled public_key short_id")
			if reality.bool("enabled", false) {
				if typ != "vmess" && typ != "vless" && typ != "trojan" {
					reality.ok = false
				}
				opts := map[string]any{}
				copyString(reality, opts, "public_key", "public-key", true)
				copyString(reality, opts, "short_id", "short-id", false)
				t.ok = t.ok && row[key] != nil && row["client-fingerprint"] != nil && row["skip-cert-verify"] == false
				row["reality-opts"] = opts
			} else if len(reality.m) > 1 {
				reality.ok = false
			}
			t.ok = t.ok && reality.ok
		}
	}
	f.ok = f.ok && t.ok
	return enabled
}

// Common transport options map field-for-field. Additional protocols, custom
// headers with list values, multiplex policies and early-data variants are
// rejected rather than guessed.
func foreignTransport(f *fields, row map[string]any, network string, v any, xray bool) {
	if network != "ws" && network != "grpc" {
		f.ok = false
		return
	}
	if row["type"] != "vmess" && row["type"] != "vless" && row["type"] != "trojan" {
		f.ok = false
		return
	}
	opts := map[string]any{}
	var t *fields
	if network == "ws" {
		keys := "type path headers"
		if xray {
			keys = "path headers host"
		}
		t = checkedFields(v, keys)
		copyString(t, opts, "path", "path", false)
		if raw, exists := t.m["headers"]; exists {
			headers, ok := raw.(map[string]any)
			t.ok = t.ok && ok
			seen := map[string]bool{}
			for key, value := range headers {
				s, ok := value.(string)
				fold := strings.ToLower(key)
				t.ok = t.ok && ok && key != "" && !seen[fold] &&
					!strings.ContainsFunc(key, func(r rune) bool {
						return !(r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || strings.ContainsRune("!#$%&'*+-.^_`|~", r))
					}) &&
					!strings.ContainsFunc(s, unicode.IsControl)
				seen[fold] = true
			}
			opts["headers"] = headers
		}
		if xray {
			if host := t.str("host", false); host != "" {
				var headers map[string]any
				if existing, ok := opts["headers"].(map[string]any); ok {
					headers = existing
				} else {
					headers = map[string]any{}
				}
				found := false
				for k, v := range headers {
					if strings.EqualFold(k, "Host") {
						found = true
						if v != host {
							t.ok = false
						}
					}
				}
				if t.ok {
					if !found {
						headers["Host"] = host
					}
					opts["headers"] = headers
				}
			}
		}
		row["ws-opts"] = opts
	} else {
		keys, service := "type service_name", "service_name"
		if xray {
			keys, service = "serviceName", "serviceName"
		}
		t = checkedFields(v, keys)
		copyString(t, opts, service, "grpc-service-name", false)
		row["grpc-opts"] = opts
	}
	row["network"] = network
	f.ok = f.ok && t.ok
}

// The embedded adapters don't implement every TLS/transport combination.
// Do not emit a profile that silently loses the supplied TLS identity or
// ALPN behavior. Source values are not replaced by speculative defaults.
func compatibleForeignTransport(row map[string]any) bool {
	network, _ := row["network"].(string)
	typ, _ := row["type"].(string)
	if row["reality-opts"] != nil && network == "ws" {
		return false
	}
	if typ == "vless" && row["flow"] != nil && row["flow"] != "xtls-rprx-vision" {
		return false
	}
	if a, exists := row["alpn"]; exists && (network == "ws" || network == "grpc") {
		alpn, ok := a.([]any)
		expected := "http/1.1"
		if network == "grpc" {
			expected = "h2"
		}
		if !ok || len(alpn) != 1 || alpn[0] != expected {
			return false
		}
	}
	if (typ == "vmess" || typ == "vless") && row["tls"] == true && network == "ws" && row["servername"] == nil {
		if opts, ok := row["ws-opts"].(map[string]any); ok {
			if headers, ok := opts["headers"].(map[string]any); ok {
				for key, value := range headers {
					if strings.EqualFold(key, "Host") && value != row["server"] {
						return false
					}
				}
			}
		}
	}
	if typ == "trojan" && network == "ws" && row["sni"] != nil && row["sni"] != row["server"] {
		opts, _ := row["ws-opts"].(map[string]any)
		headers, _ := opts["headers"].(map[string]any)
		hasHost := false
		for k := range headers {
			hasHost = hasHost || strings.EqualFold(k, "Host")
		}
		if !hasHost {
			return false
		}
	}
	return true
}

func simpleNetwork(row map[string]any, network string) bool {
	switch network {
	case "", "tcp":
		row["udp"] = network == ""
		return true
	default:
		return false // UDP-only cannot be faithfully represented.
	}
}

func convertSingBox(v any) (map[string]any, bool) {
	m, ok := v.(map[string]any)
	if !ok {
		return nil, false
	}
	typ, _ := m["type"].(string)
	common := "type tag server server_port"
	extra := ""
	native := typ
	switch typ {
	case "shadowsocks":
		native, extra = "ss", "method password network"
	case "vmess":
		extra = "uuid security alter_id network tls transport packet_encoding global_padding authenticated_length"
	case "vless":
		extra = "uuid flow network tls transport packet_encoding"
	case "trojan":
		extra = "password network tls transport"
	case "hysteria2":
		extra = "password tls up_mbps down_mbps"
	case "anytls":
		extra = "password tls idle_session_check_interval idle_session_timeout min_idle_session"
	case "tuic":
		extra = "uuid password tls"
	case "http":
		extra = "username password tls"
	case "socks":
		native, extra = "socks5", "username password version network"
	default:
		return nil, false
	}
	f := checkedFields(v, common+" "+extra)
	r := foreignEndpoint(f, "server", "server_port", f.str("tag", false), native)
	switch typ {
	case "shadowsocks":
		copyString(f, r, "method", "cipher", true)
		copyString(f, r, "password", "password", true)
	case "vmess":
		copyString(f, r, "uuid", "uuid", true)
		cipher := f.str("security", false)
		if cipher == "" {
			cipher = "auto"
		}
		r["cipher"] = cipher
		r["alterId"] = f.integer("alter_id", 0, 0, 65535)
		if _, exists := m["global_padding"]; exists {
			r["global-padding"] = f.bool("global_padding", false)
		}
		if _, exists := m["authenticated_length"]; exists {
			r["authenticated-length"] = f.bool("authenticated_length", false)
		}
	case "vless":
		copyString(f, r, "uuid", "uuid", true)
		copyString(f, r, "flow", "flow", false)
	case "trojan", "hysteria2", "anytls":
		copyString(f, r, "password", "password", true)
		if typ == "hysteria2" {
			for _, field := range []struct{ from, to string }{{"up_mbps", "up"}, {"down_mbps", "down"}} {
				if _, exists := m[field.from]; exists {
					mbps := f.integer(field.from, 0, 0, 1000000)
					r[field.to] = strconv.Itoa(mbps) + " Mbps"
				}
			}
		}
		if typ == "anytls" {
			// Mihomo takes integral seconds; reject fractional duration
			// instead of losing precision from an explicitly authored value.
			for _, field := range []struct{ from, to string }{{"idle_session_check_interval", "idle-session-check-interval"}, {"idle_session_timeout", "idle-session-timeout"}} {
				if _, exists := m[field.from]; exists {
					duration, err := time.ParseDuration(f.str(field.from, true))
					if err != nil || duration < 0 || duration%time.Second != 0 || duration/time.Second > 2147483647 {
						f.ok = false
					} else {
						r[field.to] = int(duration / time.Second)
					}
				}
			}
			if _, exists := m["min_idle_session"]; exists {
				r["min-idle-session"] = f.integer("min_idle_session", 0, 0, 2147483647)
			}
		}
	case "tuic":
		copyString(f, r, "uuid", "uuid", true)
		copyString(f, r, "password", "password", true)
	case "http", "socks":
		copyString(f, r, "username", "username", false)
		copyString(f, r, "password", "password", false)
		f.ok = f.ok && (r["username"] == nil) == (r["password"] == nil)
		if typ == "socks" {
			version := f.str("version", false)
			f.ok = f.ok && (version == "" || version == "5")
		}
	}
	if _, exists := m["packet_encoding"]; exists {
		value := f.str("packet_encoding", false)
		f.ok = f.ok && (value == "packetaddr" || value == "xudp" || (value == "" && (typ == "vmess" || f.str("network", false) == "tcp")))
		if value != "" {
			r["packet-encoding"] = value
		}
	}
	if v, exists := m["transport"]; exists {
		transport, ok := v.(map[string]any)
		kind, _ := transport["type"].(string)
		f.ok = f.ok && ok
		foreignTransport(f, r, kind, v, false)
	}
	enabled := false
	if tls, exists := m["tls"]; exists {
		enabled = foreignTLS(f, r, tls, false)
	}
	switch typ {
	case "vmess", "vless", "http":
		r["tls"] = enabled
		if typ == "vless" {
			f.ok = f.ok && enabled
		}
	case "trojan", "hysteria2", "anytls", "tuic":
		f.ok = f.ok && enabled
	}
	switch typ {
	case "shadowsocks", "vmess", "vless", "trojan", "socks":
		f.ok = f.ok && simpleNetwork(r, f.str("network", false))
	case "anytls":
		r["udp"] = true
	}
	return r, f.ok && compatibleForeignTransport(r)
}

func convertXray(v any) (map[string]any, bool) {
	f := checkedFields(v, "protocol tag settings streamSettings")
	typ := f.str("protocol", true)
	native := typ
	settingsKey := "servers"
	serverFields := "address port password level email"
	switch typ {
	case "shadowsocks":
		native, serverFields = "ss", "address port method password level email"
	case "trojan":
	case "vmess", "vless":
		settingsKey, serverFields = "vnext", "address port users"
	case "socks", "http":
		if typ == "socks" {
			native = "socks5"
		}
		serverFields = "address port users"
	default:
		return nil, false
	}
	// Current Xray writes address/port directly; older exports use one
	// vnext/servers entry. Normalize both without choosing between multiple
	// endpoints, identities or local policies.
	settings, _ := f.m["settings"].(map[string]any)
	if _, direct := settings["address"]; direct {
		extra := "address port level email"
		switch typ {
		case "vmess":
			extra += " id security alterId experiments"
		case "vless":
			extra += " id encryption flow"
		case "shadowsocks":
			extra += " method password"
		case "trojan":
			extra += " password"
		case "socks", "http":
			extra += " user pass"
		default:
			return nil, false
		}
		direct := checkedFields(settings, extra)
		direct.integer("level", 0, 0, 0)
		direct.str("email", false)
		if typ == "vmess" && direct.str("experiments", false) != "" {
			direct.ok = false
		}
		if !direct.ok {
			return nil, false
		}
		server := map[string]any{"address": settings["address"], "port": settings["port"]}
		if typ == "vmess" || typ == "vless" {
			user := map[string]any{}
			for _, k := range []string{"id", "security", "alterId", "encryption", "flow"} {
				if a, exists := settings[k]; exists {
					user[k] = a
				}
			}
			server["users"] = []any{user}
		} else if typ == "socks" || typ == "http" {
			user, pass := direct.str("user", false), direct.str("pass", false)
			if !direct.ok || (user == "") != (pass == "") {
				return nil, false
			}
			if user != "" {
				server["users"] = []any{map[string]any{"user": user, "pass": pass}}
			}
		} else {
			for _, k := range []string{"method", "password"} {
				if a, exists := settings[k]; exists {
					server[k] = a
				}
			}
		}
		settings = map[string]any{settingsKey: []any{server}}
	}
	s := checkedFields(settings, settingsKey)
	servers := s.array(settingsKey)
	if !s.ok || len(servers) != 1 {
		return nil, false
	}
	srv := checkedFields(servers[0], serverFields)
	srv.integer("level", 0, 0, 0)
	srv.str("email", false)
	row := foreignEndpoint(srv, "address", "port", f.str("tag", false), native)
	switch typ {
	case "shadowsocks":
		copyString(srv, row, "method", "cipher", true)
		copyString(srv, row, "password", "password", true)
	case "trojan":
		copyString(srv, row, "password", "password", true)
	case "vmess", "vless", "socks", "http":
		if _, exists := srv.m["users"]; !exists && (typ == "socks" || typ == "http") {
			break
		}
		users := srv.array("users")
		if len(users) != 1 {
			return nil, false
		}
		allowed := "user pass level email"
		if typ == "vmess" {
			allowed = "id alterId security level email"
		}
		if typ == "vless" {
			allowed = "id encryption flow level email"
		}
		u := checkedFields(users[0], allowed)
		u.integer("level", 0, 0, 0)
		u.str("email", false)
		switch typ {
		case "vmess":
			copyString(u, row, "id", "uuid", true)
			row["alterId"] = u.integer("alterId", 0, 0, 65535)
			cipher := u.str("security", false)
			if cipher == "" {
				cipher = "auto"
			}
			row["cipher"] = cipher
		case "vless":
			copyString(u, row, "id", "uuid", true)
			f.ok = f.ok && u.str("encryption", true) == "none"
			copyString(u, row, "flow", "flow", false)
		default:
			copyString(u, row, "user", "username", true)
			copyString(u, row, "pass", "password", true)
		}
		f.ok = f.ok && u.ok
	}
	secure := false
	if val, exists := f.m["streamSettings"]; exists {
		stream := checkedFields(val, "network security tlsSettings realitySettings wsSettings grpcSettings")
		network := stream.str("network", false)
		security := stream.str("security", false)
		switch network {
		case "", "raw", "tcp":
			stream.ok = stream.ok && stream.m["wsSettings"] == nil && stream.m["grpcSettings"] == nil
		case "ws", "grpc":
			other := "grpcSettings"
			if network == "grpc" {
				other = "wsSettings"
			}
			stream.ok = stream.ok && stream.m[other] == nil
			foreignTransport(stream, row, network, stream.m[network+"Settings"], true)
		default:
			stream.ok = false
		}
		if security != "reality" && stream.m["realitySettings"] != nil {
			stream.ok = false
		}
		switch security {
		case "", "none":
			_, configured := stream.m["tlsSettings"]
			stream.ok = stream.ok && !configured
		case "tls":
			secure = true
			if tls, exists := stream.m["tlsSettings"]; exists {
				foreignTLS(stream, row, tls, true)
			}
		case "reality":
			// Copy only the already-authored connection identity. No
			// destination guessing, fingerprint defaults or protocol tuning.
			secure = true
			reality := checkedFields(stream.m["realitySettings"], "serverName publicKey password shortId fingerprint")
			opts := map[string]any{}
			publicKey := reality.str("publicKey", false)
			password := reality.str("password", false)
			if (publicKey == "") == (password == "") {
				reality.ok = false
			}
			if publicKey == "" {
				publicKey = password
			}
			opts["public-key"] = publicKey
			copyString(reality, opts, "shortId", "short-id", false)
			key := "sni"
			if typ == "vless" || typ == "vmess" {
				key = "servername"
			}
			copyString(reality, row, "serverName", key, true)
			copyString(reality, row, "fingerprint", "client-fingerprint", true)
			row["reality-opts"] = opts
			stream.ok = stream.ok && reality.ok && stream.m["tlsSettings"] == nil && (typ == "vless" || typ == "vmess" || typ == "trojan")
		default:
			stream.ok = false
		}
		f.ok = f.ok && stream.ok
	}
	switch typ {
	case "vmess", "vless", "http":
		row["tls"] = secure
		if typ == "vless" {
			f.ok = f.ok && secure
		}
	case "trojan":
		f.ok = f.ok && secure
	case "shadowsocks", "socks":
		// Mihomo's plain SS/SOCKS adapter doesn't reproduce an Xray
		// arbitrary stream wrapper. Never discard the TLS layer.
		f.ok = f.ok && !secure
	}
	if typ != "http" {
		row["udp"] = true
	}
	return row, f.ok && srv.ok && compatibleForeignTransport(row)
}

func foreignRows(data any) ([]map[string]any, error) {
	var inputs []any
	kind := ""
	rootName := ""
	switch v := data.(type) {
	case map[string]any:
		switch {
		case v["configs"] != nil:
			f := checkedFields(v, "configs")
			inputs, kind = f.array("configs"), "sip008"
			if !f.ok {
				return nil, errDownloadInvalid
			}
		case v["servers"] != nil:
			f := checkedFields(v, "version servers bytes_used bytes_remaining")
			inputs, kind = f.array("servers"), "sip008"
			if f.integer("version", 0, 1, 1) != 1 || !f.ok {
				return nil, errDownloadInvalid
			}
		case v["outbounds"] != nil:
			f := checkedFields(v, "outbounds remarks name log")
			inputs = f.array("outbounds")
			rootName = f.str("remarks", false)
			otherName := f.str("name", false)
			if rootName == "" {
				rootName = otherName
			}
			if !f.ok {
				return nil, errDownloadInvalid
			}
		case v["protocol"] != nil || v["type"] != nil || v["server_port"] != nil:
			inputs = []any{v}
		default:
			return nil, errDownloadInvalid
		}
	case []any:
		inputs = v
		// Some clients export an array of independent, node-only profile
		// objects. Each must pass the exact same policy check.
		if len(v) > 0 && len(v) <= maxShareSubscriptionNodes {
			if first, ok := v[0].(map[string]any); ok && first["outbounds"] != nil {
				var all []map[string]any
				for _, item := range v {
					obj, ok := item.(map[string]any)
					if !ok || obj["outbounds"] == nil {
						return nil, errDownloadInvalid
					}
					part, partErr := foreignRows(obj)
					if partErr != nil {
						if nodeErr, ok := partErr.(*subscriptionRowError); ok {
							return nil, rowFailure(len(all)+nodeErr.index, nodeErr.protocol, nodeErr.reason, nodeErr.cause)
						}
						return nil, partErr
					}
					if len(all)+len(part) > maxShareSubscriptionNodes {
						return nil, errDownloadInvalid
					}
					all = append(all, part...)
				}
				return all, nil
			}
		}
	default:
		return nil, errDownloadInvalid
	}
	if len(inputs) == 0 || len(inputs) > maxShareSubscriptionNodes {
		return nil, errDownloadInvalid
	}
	rows := make([]map[string]any, 0, len(inputs))
	for i, input := range inputs {
		m, ok := input.(map[string]any)
		if !ok {
			return nil, rowFailure(i+1, nil, "invalid-parameters", nil)
		}
		var row map[string]any
		if kind == "" {
			switch {
			case m["protocol"] != nil:
				kind = "xray"
			case m["type"] != nil:
				kind = "sing-box"
			case m["server_port"] != nil:
				kind = "sip008"
			default:
				return nil, errDownloadInvalid
			}
		}
		switch kind {
		case "sip008":
			row, ok = convertSIP008(input)
		case "sing-box":
			row, ok = convertSingBox(input)
		case "xray":
			row, ok = convertXray(input)
		}
		if !ok {
			protocol := m["type"]
			if protocol == nil {
				protocol = m["protocol"]
			}
			if kind == "sip008" {
				protocol = "ss"
			}
			return nil, describeForeignRowFailure(i+1, protocol, m, row)
		}
		if len(inputs) == 1 && rootName != "" && row["name"] == "" {
			row["name"] = rootName
		}
		rows = append(rows, row)
	}
	return rows, nil
}

func foreignJSONShape(value any) bool {
	switch v := value.(type) {
	case map[string]any:
		for _, k := range []string{"servers", "configs", "outbounds", "protocol", "server_port"} {
			if _, exists := v[k]; exists {
				return true
			}
		}
		if _, exists := v["type"]; exists {
			_, server := v["server"]
			return server
		}
	case []any:
		for _, item := range v {
			if obj, ok := item.(map[string]any); ok && foreignJSONShape(obj) {
				return true
			}
		}
	}
	return false
}

func convertForeignJSON(data []byte) ([]byte, bool, error) {
	data = bytes.TrimSpace(bytes.TrimPrefix(data, []byte{0xef, 0xbb, 0xbf}))
	if len(data) == 0 || (data[0] != '{' && data[0] != '[') {
		return nil, false, nil
	}
	// Only claim recognizable JSON, leaving non-JSON YAML flow syntax and
	// unrelated data to the existing validator.
	if !json.Valid(data) {
		return nil, false, nil
	}
	if !utf8.Valid(data) {
		return nil, true, errDownloadInvalid
	}
	d := json.NewDecoder(bytes.NewReader(data))
	budget := 512 * 1024
	value, ok := readForeignValue(d, 0, &budget)
	if !ok {
		return nil, true, errDownloadInvalid
	}
	if _, err := d.Token(); err != io.EOF {
		return nil, true, errDownloadInvalid
	}
	if !foreignJSONShape(value) {
		return nil, false, nil
	}
	rows, err := foreignRows(value)
	if err != nil {
		return nil, true, err
	}
	result, err := buildImportedProfile(rows)
	return result, true, err
}

// Identify the specific failure when a supported node's required auth field
// is missing; use a bounded generic reason when conversion rejected other
// fields. Never interpolate a foreign field value into the error.
func describeForeignRowFailure(index int, protocol any, source, converted map[string]any) error {
	if safeProtocol(protocol) == "unknown" {
		return rowFailure(index, protocol, "unsupported-format", nil)
	}
	if tls, ok := source["tls"].(map[string]any); ok {
		if reality, ok := tls["reality"].(map[string]any); ok && reality["enabled"] == true {
			if key, ok := reality["public_key"].(string); !ok || strings.TrimSpace(key) == "" {
				return rowFailure(index, protocol, "missing-reality-key", nil)
			}
		}
	}
	if stream, ok := source["streamSettings"].(map[string]any); ok && stream["security"] == "reality" {
		reality, _ := stream["realitySettings"].(map[string]any)
		key, _ := reality["publicKey"].(string)
		password, _ := reality["password"].(string)
		if strings.TrimSpace(key) == "" && strings.TrimSpace(password) == "" {
			return rowFailure(index, protocol, "missing-reality-key", nil)
		}
	}
	if converted != nil {
		if err := validateImportedAuthentication(converted, index); err != nil {
			return err
		}
	}
	return rowFailure(index, protocol, "invalid-parameters", nil)
}
