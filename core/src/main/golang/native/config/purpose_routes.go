package config

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"sync"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	"github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
	R "github.com/metacubex/mihomo/rules/common"
	RW "github.com/metacubex/mihomo/rules/wrapper"
	MT "github.com/metacubex/mihomo/tunnel"
)

// Purpose routes are an independently supplied, local per-profile policy.
// They are never written to a subscription, or merged into the ordinary
// persisted/session override's replacement rule array.
type PurposeRoute struct {
	Purpose string `json:"purpose"`
	Group string `json:"group"`
	Fingerprint string `json:"fingerprint"`
}

type PurposeRoutePolicy struct {
	ProfileID string `json:"profileId"`
	Revision string `json:"revision"`
	Routes []PurposeRoute `json:"routes"`
	AppPolicy *AppPurposePolicy `json:"appPolicy,omitempty"`
}

type PurposeRouteReceipt struct {
	PurposeRoutePolicy
	AppPolicy *AppPurposeReceipt `json:"appPolicy,omitempty"`
	Status string `json:"status"`
	AvailableGroups []string `json:"availableGroups"`
	GroupFingerprints map[string]string `json:"groupFingerprints"`
}

var errPurposeInvalid = errors.New("purpose_routes_invalid_policy")
var errPurposeReselect = errors.New("purpose_routes_needs_reselect")
var profileIDPattern = regexp.MustCompile(`^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$`)
var fingerprintPattern = regexp.MustCompile(`^[0-9a-f]{64}$`)
var revisionPattern = regexp.MustCompile(`^[A-Za-z0-9_-]{1,128}$`)

type purposeDomain struct {
	host string
	suffix bool
}

// Explicitly finite, non-overlapping leaf domain packs. Two legacy category
// IDs remain valid as defaults for their independent services. Google is intentionally
// exact-host rather than a broad google.com/googleapis.com suffix which would
// also capture AI services. Shared CDN traffic and IP-only flows inherit
// the subscription. These are not comprehensive destination classifiers.
// Only these explicit parent/child relationships may inherit a route.
var purposeChildren = map[string][]string{
	"ai": {"openai", "claude", "gemini"},
	"streaming": {"youtube", "netflix", "disneyplus"},
}

var purposeDomains = map[string][]purposeDomain{
	"google": {
		{"www.google.com", false}, {"google.com", false}, {"accounts.google.com", false},
		{"mail.google.com", false}, {"maps.google.com", false}, {"www.google.co.jp", false},
		{"www.google.com.hk", false}, {"play.google.com", false}, {"drive.google.com", false},
	},
	"openai": {
		{"openai.com", true}, {"chatgpt.com", true}, {"oaistatic.com", true}, {"oaiusercontent.com", true},
	},
	"claude": {{"anthropic.com", true}, {"claude.ai", true}},
	"gemini": {{"gemini.google.com", false}, {"aistudio.google.com", false}, {"generativelanguage.googleapis.com", false}},
	"youtube": {
		{"youtube.com", true}, {"youtu.be", true}, {"youtube-nocookie.com", true},
		{"googlevideo.com", true}, {"ytimg.com", true},
	},
	"netflix": {{"netflix.com", true}, {"nflxvideo.net", true}, {"nflximg.net", true}, {"nflxext.com", true}, {"nflxso.net", true}},
	"disneyplus": {{"disneyplus.com", true}},
	"bilibili": {{"bilibili.com", true}},
	"douyin": {{"douyin.com", true}},
	"baidu": {{"baidu.com", true}},
	"tencent_video": {{"v.qq.com", true}, {"video.qq.com", true}},
	"tencent_social": {{"weixin.qq.com", true}, {"wx.qq.com", true}, {"im.qq.com", true}, {"qzone.qq.com", true}},
	"hongguo": {{"hongguoduanju.com", true}},
	"deepseek": {{"deepseek.com", true}},
	"alibaba": {{"taobao.com", true}, {"tmall.com", true}, {"1688.com", true}, {"alibaba.com", true}},
	"iqiyi": {{"iqiyi.com", true}, {"pps.tv", true}, {"ppstream.com", true}},
	"youku": {{"youku.com", true}},
	"migu": {{"miguvideo.com", true}},
	"netease": {{"music.163.com", true}},
	"xiaohongshu": {{"xiaohongshu.com", true}},
	"microsoft": {{"microsoft.com", true}, {"office.com", true}, {"office365.com", true}, {"outlook.com", true}},
	"apple": {{"apple.com", true}, {"icloud.com", true}},
	"github": {{"github.com", true}, {"githubusercontent.com", true}},
	"gitlab": {{"gitlab.com", true}},
	"huggingface": {{"huggingface.co", true}},
	"perplexity": {{"perplexity.ai", true}},
	"grok": {{"grok.com", true}, {"x.ai", true}},
	"mistral": {{"mistral.ai", true}},
	"poe": {{"poe.com", true}},
	"cursor": {{"cursor.com", true}},
	"telegram": {{"telegram.org", true}, {"t.me", true}},
	"whatsapp": {{"whatsapp.com", true}, {"whatsapp.net", true}},
	"facebook": {{"facebook.com", true}, {"fbcdn.net", true}},
	"instagram": {{"instagram.com", true}, {"cdninstagram.com", true}},
	"x_twitter": {{"x.com", true}, {"twitter.com", true}, {"twimg.com", true}},
	"reddit": {{"reddit.com", true}, {"redd.it", true}},
	"discord": {{"discord.com", true}, {"discord.gg", true}},
	"signal": {{"signal.org", true}},
	"linkedin": {{"linkedin.com", true}},
	"tiktok": {{"tiktok.com", true}},
	"spotify": {{"spotify.com", true}, {"scdn.co", true}},
	"twitch": {{"twitch.tv", true}, {"ttvnw.net", true}},
	"prime_video": {{"primevideo.com", true}},
	"hbo_max": {{"max.com", true}, {"hbomax.com", true}},
	"hulu": {{"hulu.com", true}},
	"steam": {{"steampowered.com", true}, {"steamcommunity.com", true}, {"steamstatic.com", true}},
	"epic": {{"epicgames.com", true}},
	"xbox": {{"xbox.com", true}},
	"playstation": {{"playstation.com", true}, {"playstation.net", true}},
	"nintendo": {{"nintendo.com", true}, {"nintendo.net", true}},
	"zoom": {{"zoom.us", true}, {"zoom.com", true}},
	"slack": {{"slack.com", true}},
	"notion": {{"notion.so", true}, {"notion.com", true}},
	"dropbox": {{"dropbox.com", true}, {"dropboxusercontent.com", true}},
	"amazon": {{"amazon.com", true}},
	"ebay": {{"ebay.com", true}},
	"paypal": {{"paypal.com", true}},
	"wikipedia": {{"wikipedia.org", true}, {"wikimedia.org", true}},
	"qwen": {{"qwen.ai", true}},
	"kimi": {{"kimi.com", true}, {"moonshot.cn", true}},
	"doubao": {{"doubao.com", true}},
	"yuanbao": {{"yuanbao.tencent.com", true}},
	"zhipu": {{"bigmodel.cn", true}, {"chatglm.cn", true}},
	"kuaishou": {{"kuaishou.com", true}},
	"weibo": {{"weibo.com", true}, {"weibo.cn", true}},
	"zhihu": {{"zhihu.com", true}},
	"douban": {{"douban.com", true}},
	"mango_tv": {{"mgtv.com", true}},
	"qq_music": {{"y.qq.com", true}},
	"kugou": {{"kugou.com", true}},
	"kuwo": {{"kuwo.cn", true}},
	"jd": {{"jd.com", true}},
	"pinduoduo": {{"pinduoduo.com", true}, {"yangkeduo.com", true}},
	"meituan": {{"meituan.com", true}, {"dianping.com", true}},
	"eleme": {{"ele.me", true}},
	"alipay": {{"alipay.com", true}},
	"amap": {{"amap.com", true}},
	"didi": {{"didiglobal.com", true}, {"didichuxing.com", true}},
	"ctrip": {{"ctrip.com", true}},
	"fliggy": {{"fliggy.com", true}},
	"railway_12306": {{"12306.cn", true}},
	"wps": {{"wps.cn", true}, {"wps.com", true}, {"kdocs.cn", true}},
	"feishu": {{"feishu.cn", true}},
	"dingtalk": {{"dingtalk.com", true}},
	"tencent_meeting": {{"meeting.tencent.com", true}},
	"alicloud_drive": {{"aliyundrive.com", true}, {"alipan.com", true}},
	"quark": {{"quark.cn", true}},
	"xunlei": {{"xunlei.com", true}},
	"huawei": {{"huawei.com", true}},
	"xiaomi": {{"mi.com", true}, {"xiaomi.com", true}},
}

func init() {
	for parent, children := range purposeChildren {
		for _, child := range children {
			purposeDomains[parent] = append(purposeDomains[parent], purposeDomains[child]...)
		}
	}
}

var purposeOrder = []string{"google", "ai", "openai", "claude", "gemini", "streaming", "youtube", "netflix", "disneyplus", "bilibili", "douyin", "baidu", "tencent_video",
	"tencent_social", "hongguo", "deepseek", "alibaba", "iqiyi", "youku", "migu", "netease", "xiaohongshu",
	"microsoft", "apple", "github", "gitlab", "huggingface", "perplexity",
	"grok", "mistral", "poe", "cursor", "telegram", "whatsapp",
	"facebook", "instagram", "x_twitter", "reddit", "discord", "signal",
	"linkedin", "tiktok", "spotify", "twitch", "prime_video", "hbo_max",
	"hulu", "steam", "epic", "xbox", "playstation", "nintendo",
	"zoom", "slack", "notion", "dropbox", "amazon", "ebay",
	"paypal", "wikipedia", "qwen", "kimi", "doubao", "yuanbao",
	"zhipu", "kuaishou", "weibo", "zhihu", "douban", "mango_tv",
	"qq_music", "kugou", "kuwo", "jd", "pinduoduo", "meituan",
	"eleme", "alipay", "amap", "didi", "ctrip", "fliggy",
	"railway_12306", "wps", "feishu", "dingtalk", "tencent_meeting", "alicloud_drive",
	"quark", "xunlei", "huawei", "xiaomi",
}

const maxPurposeWebsites = 32
const websitePurposePrefix = "website:"

// Custom website IDs are an explicitly authored exact host, never a URL,
// suffix, wildcard, IP literal or automatically normalized wire value.
func customWebsiteHost(id string) (string, bool) {
	if !strings.HasPrefix(id, websitePurposePrefix) {
		return "", false
	}
	host := id[len(websitePurposePrefix):]
	if len(host) == 0 || len(host) > 253 {
		return "", false
	}
	labels := strings.Split(host, ".")
	if len(labels) < 2 {
		return "", false
	}
	for _, label := range labels {
		if len(label) == 0 || len(label) > 63 || label[0] == '-' || label[len(label)-1] == '-' {
			return "", false
		}
		for i := 0; i < len(label); i++ {
			c := label[i]
			if (c < 'a' || c > 'z') && (c < '0' || c > '9') && c != '-' {
				return "", false
			}
		}
	}
	last := labels[len(labels)-1]
	switch last {
	case "local", "localhost", "internal", "lan", "home", "test", "invalid":
		return "", false
	}
	if !strings.ContainsAny(last, "abcdefghijklmnopqrstuvwxyz") {
		return "", false
	}
	return host, true
}

// Both wire decoding and native overlay building fail closed on unknown,
// duplicate and excessive settings. Custom IDs have their own independent cap.
func validatePurposeIDs(routes []PurposeRoute) ([]string, error) {
	if len(routes) > len(purposeOrder)+maxPurposeWebsites {
		return nil, errPurposeInvalid
	}
	seen := make(map[string]bool, len(routes))
	var custom []string
	for _, route := range routes {
		id := route.Purpose
		if seen[id] {
			return nil, errPurposeInvalid
		}
		seen[id] = true
		if len(purposeDomains[id]) != 0 {
			continue
		}
		if _, ok := customWebsiteHost(id); !ok || len(custom) >= maxPurposeWebsites {
			return nil, errPurposeInvalid
		}
		custom = append(custom, id)
	}
	sort.Strings(custom)
	return custom, nil
}

func decodePurposePolicy(path, content string) (PurposeRoutePolicy, error) {
	var policy PurposeRoutePolicy
	if len(content) == 0 || len(content) > 384*1024 {
		return policy, errPurposeInvalid
	}
	// Decode the legacy website policy strictly, but isolate the optional
	// app policy. A malformed local app overlay cannot invalidate websites
	// or stop a previously valid VPN profile.
	var wire struct {
		ProfileID string `json:"profileId"`
		Revision string `json:"revision"`
		Routes []PurposeRoute `json:"routes"`
		AppPolicy json.RawMessage `json:"appPolicy"`
	}
	dec := json.NewDecoder(strings.NewReader(content))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&wire); err != nil {
		return PurposeRoutePolicy{}, errPurposeInvalid
	}
	policy = PurposeRoutePolicy{
		ProfileID: wire.ProfileID, Revision: wire.Revision, Routes: wire.Routes,
		AppPolicy: decodeAppPurposePolicy(wire.AppPolicy),
	}
	if !profileIDPattern.MatchString(policy.ProfileID) ||
		policy.ProfileID != filepath.Base(filepath.Clean(path)) || !revisionPattern.MatchString(policy.Revision) ||
		policy.Routes == nil || len(policy.Routes) > len(purposeOrder)+maxPurposeWebsites {
		return PurposeRoutePolicy{}, errPurposeInvalid
	}
	var rest any
	if dec.Decode(&rest) != io.EOF {
		return PurposeRoutePolicy{}, errPurposeInvalid
	}
	if len(wire.AppPolicy) == 0 && len(content) > 192*1024 {
		return PurposeRoutePolicy{}, errPurposeInvalid
	}
	if _, err := validatePurposeIDs(policy.Routes); err != nil {
		return PurposeRoutePolicy{}, err
	}
	for _, route := range policy.Routes {
		if strings.TrimSpace(route.Group) == "" || len(route.Group) > 512 || strings.ContainsAny(route.Group, "\x00\r\n") ||
			!fingerprintPattern.MatchString(route.Fingerprint) {
			return PurposeRoutePolicy{}, errPurposeInvalid
		}
	}
	return policy, nil
}

// v1 accepts only explicitly configured manual selectors with nonlocal static
// leaf members. Remote provider initialization and nested groups can change to
// a local fallback after configuration parsing; we deliberately refuse those
// instead of promising a route that might silently become DIRECT.
func eligiblePurposeGroup(cfg *config.Config, name string) bool {
	if cfg == nil || name == "GLOBAL" {
		return false
	}
	p := cfg.Proxies[name]
	if p == nil || p.Type() != C.Selector || p.Name() != name {
		return false
	}
	group, ok := p.Adapter().(outboundgroup.ProxyGroup)
	if !ok || group.Hidden() || group.Name() != name {
		return false
	}
	providers := group.Providers()
	if len(providers) != 1 {
		return false
	}
	pd := providers[0]
	if pd == nil || pd.VehicleType() != P.Compatible || pd.Name() != name || cfg.Providers[name] != pd {
		return false
	}
	declared := make(map[C.Proxy]bool)
	for _, member := range pd.Proxies() {
		if member == nil || cfg.Proxies[member.Name()] != member {
			return false
		}
		switch member.Type() {
		case C.Shadowsocks, C.ShadowsocksR, C.Snell, C.Socks5, C.Http, C.Vmess, C.Vless,
			C.Trojan, C.Hysteria, C.Hysteria2, C.WireGuard, C.Tuic, C.Ssh, C.Mieru, C.AnyTLS,
			C.Sudoku, C.Masque, C.TrustTunnel, C.Naive, C.ShadowQuic, C.OpenVPN:
		default:
			return false
		}
		declared[member] = true
	}
	members := group.Proxies()
	if len(declared) == 0 || len(members) == 0 {
		return false
	}
	matched := 0
	current := group.Now()
	seenNames := make(map[string]bool)
	for _, member := range members {
		if member == nil || !declared[member] || seenNames[member.Name()] {
			return false
		}
		seenNames[member.Name()] = true
		if member.Name() == current {
			matched++
		}
	}
	return matched == 1
}

// The external controller may replace live rules outside this load transaction.
// v1 refuses to promise an independently applied overlay in that configuration.
func purposeControllerCompatible(cfg *config.Config) bool {
	if cfg.Controller == nil {
		return true
	}
	c := cfg.Controller
	return c.ExternalController == "" && c.ExternalControllerTLS == "" &&
		c.ExternalControllerUnix == "" && c.ExternalControllerPipe == ""
}

// Fingerprint exact effective static member definitions and the selector
// declaration. Canonical JSON sorts map keys; member order in the actual
// selector is included. Only the digest leaves native memory via private IPC,
// never raw subscriptions, proxy credentials or endpoint addresses.
func purposeGroupFingerprints(raw *config.RawConfig, cfg *config.Config) map[string]string {
	result := make(map[string]string)
	if raw == nil || !purposeControllerCompatible(cfg) {
		return result
	}
	rawGroups := make(map[string]map[string]any)
	for _, mapping := range raw.ProxyGroup {
		if name, ok := mapping["name"].(string); ok {
			rawGroups[name] = mapping
		}
	}
	rawMembers := make(map[string]map[string]any)
	for _, mapping := range raw.Proxy {
		if name, ok := mapping["name"].(string); ok {
			rawMembers[name] = mapping
		}
	}
	for name, declaration := range rawMembers {
		if !purposeLeaf(cfg, name) || declaration["dialer-proxy"] != nil {
			continue
		}
		content, err := json.Marshal(declaration)
		if err != nil {
			continue
		}
		sum := sha256.Sum256(append([]byte("purpose-node-v1:"), content...))
		result[name] = hex.EncodeToString(sum[:])
	}
	for name, declaration := range rawGroups {
		if !eligiblePurposeGroup(cfg, name) {
			continue
		}
		group := cfg.Proxies[name].Adapter().(outboundgroup.ProxyGroup)
		declared := group.Providers()[0].Proxies()
		members := make([]map[string]any, 0, len(declared))
		complete := true
		for _, member := range declared {
			mapping := rawMembers[member.Name()]
			if mapping == nil {
				complete = false
				break
			}
			members = append(members, mapping)
		}
		if !complete {
			continue
		}
		order := make([]string, 0, len(group.Proxies()))
		for _, member := range group.Proxies() {
			order = append(order, member.Name())
		}
		identity := struct {
			Version int `json:"version"`
			Group map[string]any `json:"group"`
			Members []map[string]any `json:"members"`
			Order []string `json:"order"`
		}{1, declaration, members, order}
		content, err := json.Marshal(identity)
		if err != nil {
			continue
		}
		sum := sha256.Sum256(content)
		result[name] = hex.EncodeToString(sum[:])
	}
	return result
}

// Leaf selections do not change the shared selector used by other services.
func purposeLeaf(cfg *config.Config, name string) bool {
	if cfg == nil || cfg.Proxies[name] == nil || cfg.Proxies[name].Name() != name {
		return false
	}
	switch cfg.Proxies[name].Type() {
	case C.Shadowsocks, C.Vmess, C.Vless, C.Trojan, C.Hysteria2, C.AnyTLS:
		return true
	}
	return false
}

func availablePurposeGroups(fingerprints map[string]string) []string {
	names := make([]string, 0, len(fingerprints))
	for name := range fingerprints {
		names = append(names, name)
	}
	sort.Strings(names)
	return names
}

// Build a fresh rule slice. Earlier authored rules, including REJECT/DIRECT,
// retain their original ordering, object identity, and first-match semantics.
// Explicit local rules only supplement a profile's first terminal MATCH (or
// the end when none exists). No subscriptions, DNS or proxy groups are edited.
func buildPurposeOverlay(cfg *config.Config, policy PurposeRoutePolicy, fingerprints map[string]string) ([]C.Rule, error) {
	if len(policy.Routes) == 0 {
		return cfg.Rules, nil
	}
	if !purposeControllerCompatible(cfg) {
		return nil, errPurposeReselect
	}
	custom, err := validatePurposeIDs(policy.Routes)
	if err != nil {
		return nil, err
	}
	targets := make(map[string]string, len(policy.Routes))
	// Eligibility scans the static selector membership. Several purposes can
	// share a large group; validate it once, but compare every saved fingerprint.
	validated := make(map[string]bool)
	for _, route := range policy.Routes {
		if !fingerprintPattern.MatchString(route.Fingerprint) || fingerprints[route.Group] != route.Fingerprint {
			return nil, errPurposeReselect
		}
		if !validated[route.Group] {
			if !eligiblePurposeGroup(cfg, route.Group) && !purposeLeaf(cfg, route.Group) {
				return nil, errPurposeReselect
			}
			validated[route.Group] = true
		}
		targets[route.Purpose] = route.Group
	}
	var additions []C.Rule
	// Explicit exact-host settings precede the local service defaults, but the
	// subscription's authored rules are still installed before every supplement.
	for _, id := range custom {
		host, _ := customWebsiteHost(id)
		additions = append(additions, RW.NewRuleWrapper(R.NewDomain(host, targets[id])))
	}
	// A category default is expanded to its children only when that child has
	// no explicit selection. Do not emit duplicate rules; authored rules remain
	// ahead of every local supplement. Clearing a child restores its parent.
	for parent, children := range purposeChildren {
		if target, selected := targets[parent]; selected {
			for _, child := range children {
				if _, explicit := targets[child]; !explicit {
					targets[child] = target
				}
			}
		}
	}
	for _, name := range purposeOrder {
		if _, category := purposeChildren[name]; category {
			continue
		}
		target, selected := targets[name]
		if !selected {
			continue
		}
		for _, domain := range purposeDomains[name] {
			var rule C.Rule
			if domain.suffix {
				rule = R.NewDomainSuffix(domain.host, target)
			} else {
				rule = R.NewDomain(domain.host, target)
			}
			additions = append(additions, RW.NewRuleWrapper(rule))
		}
	}
	firstMatch := len(cfg.Rules)
	for i, rule := range cfg.Rules {
		if rule.RuleType() == C.MATCH {
			firstMatch = i
			break
		}
	}
	merged := make([]C.Rule, 0, len(cfg.Rules)+len(additions))
	merged = append(merged, cfg.Rules[:firstMatch]...)
	merged = append(merged, additions...)
	merged = append(merged, cfg.Rules[firstMatch:]...)
	return merged, nil
}

// Verify the exact installed core objects rather than simply echoing the
// request. A stale profile or superseded runtime must not be reported applied.
func purposeOverlayInstalled(cfg *config.Config, policy PurposeRoutePolicy) bool {
	if len(policy.Routes) == 0 {
		return true
	}
	actual := MT.Rules()
	if len(actual) != len(cfg.Rules) {
		return false
	}
	for i, rule := range cfg.Rules {
		if actual[i] != rule {
			return false
		}
	}
	proxies := MT.Proxies()
	// Recheck live adapter identity and safety on every receipt, once per
	// distinct target. Do not cache across queries or omit any authored rule.
	checked := make(map[string]bool)
	for _, route := range policy.Routes {
		if checked[route.Group] {
			continue
		}
		if proxies[route.Group] != cfg.Proxies[route.Group] || (!eligiblePurposeGroup(cfg, route.Group) && !purposeLeaf(cfg, route.Group)) {
			return false
		}
		checked[route.Group] = true
	}
	return true
}

var purposeReceiptLock sync.RWMutex
var currentPurposeConfig *config.Config
var currentPurposeReceipt = PurposeRouteReceipt{
	PurposeRoutePolicy: PurposeRoutePolicy{Routes: []PurposeRoute{}},
	Status: "follow_subscription",
	AvailableGroups: []string{},
	GroupFingerprints: map[string]string{},
}

func publishPurposeReceipt(policy PurposeRoutePolicy, fingerprints map[string]string, cfg *config.Config, appReceipts ...*AppPurposeReceipt) {
	var appReceipt *AppPurposeReceipt
	if len(appReceipts) > 0 {
		appReceipt = appReceipts[0]
	}
	if policy.Routes == nil {
		policy.Routes = []PurposeRoute{}
	}
	if fingerprints == nil {
		fingerprints = map[string]string{}
	}
	groups := availablePurposeGroups(fingerprints)
	status := "follow_subscription"
	if len(policy.Routes) > 0 {
		status = "applied"
	}
	purposeReceiptLock.Lock()
	defer purposeReceiptLock.Unlock()
	currentPurposeConfig = nil
	if cfg != nil && (len(policy.Routes) > 0 || appReceipt != nil) {
		currentPurposeConfig = &config.Config{Rules: cfg.Rules, Proxies: cfg.Proxies, Providers: cfg.Providers}
	}
	currentPurposeReceipt = PurposeRouteReceipt{PurposeRoutePolicy: policy, AppPolicy: appReceipt, Status: status, AvailableGroups: groups, GroupFingerprints: fingerprints}
}

func QueryPurposeRoutes() string {
	profileLoadLock.Lock()
	defer profileLoadLock.Unlock()
	purposeReceiptLock.RLock()
	defer purposeReceiptLock.RUnlock()
	receipt := currentPurposeReceipt
	if receipt.Status == "applied" {
		if currentPurposeConfig == nil || !purposeOverlayInstalled(currentPurposeConfig, receipt.PurposeRoutePolicy) {
			receipt.Status = "invalid"
			receipt.AvailableGroups = []string{}
			receipt.GroupFingerprints = map[string]string{}
		} else if MT.Mode() != MT.Rule {
			receipt.Status = "inactive"
		}
	}
	receipt.AppPolicy = verifiedAppPurposeReceipt(currentPurposeConfig, receipt.AppPolicy, receipt.GroupFingerprints)
	content, _ := json.Marshal(receipt)
	return string(content)
}
