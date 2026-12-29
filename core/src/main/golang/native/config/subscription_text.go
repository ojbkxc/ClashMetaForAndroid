package config

import (
	"encoding/csv"
	"net"
	"strconv"
	"strings"
	"unicode"
	"unicode/utf8"
)

// A node-list export from Surge (name = protocol, host, port, ...)
// or Quantumult X (protocol = host:port, ..., tag=name) may be imported
// without executing scripts, downloading remote resources or discarding rules.
// Only the unquoted, field-for-field subset below is accepted.
func foreignTextLine(line string, qx bool) (map[string]any, bool) {
	left, right, ok := strings.Cut(line, "=")
	if !ok || strings.ContainsAny(line, "\\\"'") || strings.ContainsFunc(line, unicode.IsControl) {
		return nil, false
	}
	left = strings.TrimSpace(left)
	parts := strings.Split(right, ",")
	for i := range parts {
		parts[i] = strings.TrimSpace(parts[i])
	}
	var name, protocol, host, port string
	var entries []string
	if qx {
		protocol = left
		host, port, _ = net.SplitHostPort(parts[0])
		entries = parts[1:]
	} else {
		if len(parts) < 3 {
			return nil, false
		}
		name, protocol, host, port = left, parts[0], parts[1], parts[2]
		if strings.ContainsAny(host, "[]") {
			if !strings.HasPrefix(host, "[") || !strings.HasSuffix(host, "]") {
				return nil, false
			}
			host = host[1 : len(host)-1]
			if net.ParseIP(host) == nil || !strings.Contains(host, ":") {
				return nil, false
			}
		}
		entries = parts[3:]
	}
	p, err := strconv.Atoi(port)
	if err != nil || p < 1 || p > 65535 || host == "" || strings.ContainsAny(host, " /?#@") {
		return nil, false
	}
	m := map[string]string{}
	for _, entry := range entries {
		k, v, ok := strings.Cut(entry, "=")
		k, v = strings.TrimSpace(k), strings.TrimSpace(v)
		if !ok || k == "" || v == "" {
			return nil, false
		}
		if _, duplicate := m[k]; duplicate {
			return nil, false
		}
		m[k] = v
	}
	take := func(k string) string { v := m[k]; delete(m, k); return v }
	boolean := func(k string, def bool) bool {
		v := take(k)
		switch v {
		case "":
			return def
		case "true":
			return true
		case "false":
			return false
		default:
			ok = false
			return def
		}
	}
	if qx {
		name = take("tag")
	}
	typ := protocol
	switch protocol {
	case "ss", "shadowsocks":
		typ = "ss"
	case "http", "https":
		typ = "http"
	case "socks5", "socks5-tls":
		typ = "socks5"
	case "vmess", "vless", "trojan":
	default:
		return nil, false
	}
	r := map[string]any{"name": name, "type": typ, "server": host, "port": p}
	udp := boolean("udp-relay", !qx && (typ == "trojan" || typ == "vmess" || typ == "vless"))
	if typ != "http" {
		r["udp"] = udp
	} else if udp {
		return nil, false
	}
	// TCP Fast Open is only carried over when the source explicitly sets
	// it; don't introduce new transport behavior during conversion.
	tfo := "tfo"
	if qx {
		tfo = "fast-open"
	}
	if _, exists := m[tfo]; exists {
		r["tfo"] = boolean(tfo, false)
	}
	if typ == "ss" {
		method := "encrypt-method"
		if qx {
			method = "method"
		}
		cipher, password := take(method), take("password")
		if cipher == "" || password == "" {
			return nil, false
		}
		r["cipher"], r["password"] = cipher, password
	} else if typ == "vmess" || typ == "vless" {
		key := "username"
		if qx {
			key = "password"
		}
		id := take(key)
		if id == "" {
			return nil, false
		}
		r["uuid"] = id
		if qx && typ == "vless" && take("method") != "none" {
			return nil, false
		}
		if typ == "vmess" {
			cipher := "aes-128-gcm"
			if !qx {
				if v := take("encrypt-method"); v != "" {
					cipher = v
				}
			}
			if qx {
				cipher = take("method")
				if cipher == "" || !boolean("aead", true) {
					return nil, false
				}
			}
			if cipher == "chacha20-ietf-poly1305" {
				cipher = "chacha20-poly1305"
			}
			r["cipher"], r["alterId"] = cipher, 0
		}
	} else if typ == "trojan" {
		password := take("password")
		if password == "" {
			return nil, false
		}
		r["password"] = password
	} else {
		username, password := take("username"), take("password")
		if (username == "") != (password == "") {
			return nil, false
		}
		if username != "" {
			r["username"], r["password"] = username, password
		}
	}
	// Plain SS has no TLS wrapper in this subset. Do not drop obfs,
	// certificates, pinning, scripts, chains or other advanced fields.
	if typ != "ss" {
		tls := (typ == "trojan" || protocol == "https" || protocol == "socks5-tls")
		if qx {
			tls = boolean("over-tls", tls)
		} else {
			tls = boolean("tls", tls)
		}
		if qx && (typ == "vmess" || typ == "vless") {
			if obfs := take("obfs"); obfs != "" {
				if obfs != "over-tls" || tls {
					return nil, false
				}
				tls = true
				if host := take("obfs-host"); host != "" {
					if _, exists := m["tls-host"]; exists {
						return nil, false
					}
					m["tls-host"] = host
				}
			}
		}
		if typ == "trojan" || typ == "vless" || protocol == "https" || protocol == "socks5-tls" {
			ok = ok && tls
		}
		if typ != "trojan" {
			r["tls"] = tls
		}
		sniKey := "sni"
		if qx {
			sniKey = "tls-host"
		}
		sni := take(sniKey)
		if sni != "" {
			if !tls || typ == "socks5" {
				return nil, false
			}
			nativeKey := "sni"
			if typ == "vmess" || typ == "vless" {
				nativeKey = "servername"
			}
			r[nativeKey] = sni
		}
		if qx {
			if _, exists := m["tls-verification"]; exists {
				if !tls {
					return nil, false
				}
				r["skip-cert-verify"] = !boolean("tls-verification", true)
			}
		} else if _, exists := m["skip-cert-verify"]; exists {
			if !tls {
				return nil, false
			}
			r["skip-cert-verify"] = boolean("skip-cert-verify", false)
		}
	}
	return r, ok && len(m) == 0
}

func loonTextLine(line string) (map[string]any, bool) {
	name, body, ok := strings.Cut(line, "=")
	if !ok || strings.ContainsFunc(line, unicode.IsControl) || strings.ContainsRune(line, '\\') {
		return nil, false
	}
	reader := csv.NewReader(strings.NewReader(strings.TrimSpace(body)))
	reader.TrimLeadingSpace = true
	a, err := reader.Read()
	if err != nil || len(a) < 4 {
		return nil, false
	}
	typ := ""
	switch strings.TrimSpace(a[0]) {
	case "Shadowsocks":
		typ = "ss"
	case "ShadowsocksR":
		typ = "ssr"
	case "VMess":
		typ = "vmess"
	case "VLESS":
		typ = "vless"
	case "Trojan":
		typ = "trojan"
	default:
		return nil, false
	}
	host := strings.TrimSpace(a[1])
	if strings.ContainsAny(host, "[]") {
		if !strings.HasPrefix(host, "[") || !strings.HasSuffix(host, "]") {
			return nil, false
		}
		host = host[1 : len(host)-1]
		if net.ParseIP(host) == nil || !strings.Contains(host, ":") {
			return nil, false
		}
	}
	port, err := strconv.Atoi(strings.TrimSpace(a[2]))
	if err != nil || port < 1 || port > 65535 || host == "" || strings.ContainsAny(host, " /?#@") {
		return nil, false
	}
	row := map[string]any{"name": strings.TrimSpace(name), "type": typ, "server": host, "port": port}
	i := 3
	if typ == "ss" || typ == "ssr" || typ == "vmess" {
		if len(a) < 5 {
			return nil, false
		}
		cipher := strings.TrimSpace(a[i])
		i++
		if cipher == "" {
			return nil, false
		}
		row["cipher"] = cipher
	}
	credential := a[i]
	i++
	if credential == "" || strings.ContainsFunc(credential, unicode.IsControl) {
		return nil, false
	}
	if typ == "vless" || typ == "vmess" {
		row["uuid"] = credential
	} else {
		row["password"] = credential
	}
	m := map[string]string{}
	for _, field := range a[i:] {
		key, value, ok := strings.Cut(field, "=")
		key = strings.TrimSpace(key)
		value = strings.TrimSpace(value)
		if !ok || key == "" || strings.ContainsAny(value, "\"'") {
			return nil, false
		}
		if _, exists := m[key]; exists {
			return nil, false
		}
		m[key] = value
	}
	take := func(k string) string { v := m[k]; delete(m, k); return v }
	boolField := func(k string, def bool) bool {
		v := take(k)
		switch v {
		case "":
			return def
		case "true":
			return true
		case "false":
			return false
		default:
			ok = false
			return def
		}
	}
	udp := boolField("udp", false)
	// Loon's per-node QUIC policy is not equivalent to a native UDP switch.
	blockQuic := boolField("block-quic", true)
	if udp && blockQuic {
		return nil, false
	}
	row["udp"] = udp
	if _, exists := m["fast-open"]; exists {
		row["tfo"] = boolField("fast-open", false)
	}
	if typ == "ssr" {
		protocol, obfs := take("protocol"), take("obfs")
		if protocol == "" || obfs == "" {
			return nil, false
		}
		row["protocol"], row["obfs"] = protocol, obfs
		row["protocol-param"], row["obfs-param"] = take("protocol-param"), take("obfs-param")
	}
	if typ == "vmess" || typ == "vless" || typ == "trojan" {
		if transport := take("transport"); transport != "" && transport != "tcp" {
			return nil, false
		}
		tls := boolField("over-tls", typ == "trojan")
		if (typ == "vless" || typ == "trojan") && !tls {
			return nil, false
		}
		if typ != "trojan" {
			row["tls"] = tls
		}
		if sni := take("sni"); sni != "" {
			if !tls {
				return nil, false
			}
			key := "servername"
			if typ == "trojan" {
				key = "sni"
			}
			row[key] = sni
		}
		if _, exists := m["skip-cert-verify"]; exists {
			if !tls {
				return nil, false
			}
			row["skip-cert-verify"] = boolField("skip-cert-verify", false)
		}
		if typ == "vmess" {
			n := 0
			if value := take("alterId"); value != "" {
				n, err = strconv.Atoi(value)
				if err != nil || n < 0 || n > 65535 {
					return nil, false
				}
			}
			row["alterId"] = n
		}
	}
	return row, ok && len(m) == 0
}

func convertForeignText(data []byte) ([]byte, bool, error) {
	if !utf8.Valid(data) {
		return nil, false, nil
	}
	text := strings.TrimPrefix(string(data), "\ufeff")
	lines := strings.Split(text, "\n")
	format := ""
	rows := make([]map[string]any, 0)
	for _, raw := range lines {
		line := strings.TrimSpace(raw)
		if line == "" || strings.HasPrefix(line, "#") || strings.HasPrefix(line, ";") || strings.HasPrefix(line, "//") {
			continue
		}
		if line == "[Proxy]" || line == "[server_local]" {
			if format != "" || len(rows) > 0 {
				return nil, true, errDownloadInvalid
			}
			if line == "[Proxy]" {
				format = "surge"
			} else {
				format = "qx"
			}
			continue
		}
		if format == "" {
			// Only claim recognizable records, never ordinary URLs,
			// random key=value text, or foreign full-config sections.
			left, right, ok := strings.Cut(line, "=")
			if !ok {
				return nil, false, nil
			}
			left = strings.TrimSpace(left)
			first, _, _ := strings.Cut(strings.TrimSpace(right), ",")
			switch left {
			case "shadowsocks", "vmess", "vless", "trojan", "http", "socks5":
				if _, _, err := net.SplitHostPort(strings.TrimSpace(first)); err == nil {
					format = "qx"
				}
			}
			if format == "" {
				switch strings.TrimSpace(first) {
				case "ss", "shadowsocks", "vmess", "vless", "trojan", "http", "https", "socks5", "socks5-tls", "Shadowsocks", "ShadowsocksR", "VMess", "VLESS", "Trojan":
					format = "surge"
				default:
					return nil, false, nil
				}
			}
		}
		if len(rows) >= maxShareSubscriptionNodes {
			return nil, true, errDownloadInvalid
		}
		var r map[string]any
		var ok bool
		_, body, _ := strings.Cut(line, "=")
		first, _, _ := strings.Cut(strings.TrimSpace(body), ",")
		switch strings.TrimSpace(first) {
		case "Shadowsocks", "ShadowsocksR", "VMess", "VLESS", "Trojan":
			if format == "qx" {
				return nil, true, errDownloadInvalid
			}
			r, ok = loonTextLine(line)
		default:
			r, ok = foreignTextLine(line, format == "qx")
		}
		if !ok {
			protocol := strings.TrimSpace(first)
			if format == "qx" {
				left, _, _ := strings.Cut(line, "=")
				protocol = strings.TrimSpace(left)
			}
			return nil, true, rowFailure(len(rows)+1, protocol, "invalid-parameters", nil)
		}
		rows = append(rows, r)
	}
	if format == "" {
		return nil, false, nil
	}
	out, err := buildImportedProfile(rows)
	return out, true, err
}
