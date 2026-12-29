# Built-in purpose-routing domain scope

These are **supplemental**, device-local, opt-in routes for the active profile. Nothing is selected automatically. They match the finite domain names below only; they do not identify all app traffic or shared CDN/IP endpoints. They neither rewrite subscriptions nor select lines for users.

## Using the service picker (使用说明)

1. Connect with the desired profile in **Rule** mode (规则). Open **Proxy → Routing** at the right of the region filters（代理 → 地区筛选最右侧「分流」）.
2. The initial view lists explicitly configured service and website routes. Tap **Add** (添加) to browse the service library or add a custom website; search there by service name across the complete built-in catalog. Service icons are bundled local illustrations. Tap a service and search/select a target from the currently verified list. For example, select a fixed node for one service or an eligible selector group for several services. Confirm **Save and apply**; the binding is saved only for the active profile. It does not change the shared group's selected member or the main routing mode.
3. Check the resulting receipt: **loaded** means the local supplemental rules were verified by the core, not that a specific request used one or that a service is reachable. Saved/pending, inactive, reselect and unverified are distinct states. If a profile’s source or target identity changes and a saved binding is no longer valid, select a verified target again or remove the saved choice; an old same-name target is not silently trusted. Switching profiles uses each profile’s own saved bindings, if any.
4. To remove a service override, choose its **Inherit default** option if a category default exists, or **Follow subscription** if not. To remove the category default itself, clear that category's saved choice. Confirm each removal. The **Configured** tab contains explicit saved bindings; an inherited row is not an extra saved binding.
5. If stale supplemental selections prevent a connection, disconnect and use Home **用途路线恢复** (restore purpose routes). This recovery screen shows only saved bindings and permits their explicit removal, one by one, without starting the VPN. Reconnect manually when the unwanted bindings have been removed.

Only targets explicitly offered by the core are available, including eligible fixed nodes and eligible manual selectors with verified static remote members. Choosing the same selector group for several services means those services use the group's actual selection. It does not create independently selected members. No target is inferred from a node name, country, latency, or service.

## Rule priority and traffic coverage

In Rule mode the order is:

1. Original subscription/profile rules before the first terminal `MATCH`, including existing `DIRECT` and `REJECT`. Their order is unchanged.
2. An explicitly configured local custom website (exact hostname only).
3. The explicit local service binding, or its saved category default if the service has no explicit choice, for the service's finite recognized domain scope.
4. The original terminal `MATCH` and remaining rules. With no terminal `MATCH`, local supplement rules are appended at the end.

Absent a matching local binding, the original subscription/profile's behavior is unchanged. These supplements are inactive outside Rule mode, including Global and Direct modes. They do not change DNS, TUN, transport protocols, location/region detection, carrier charging, or service/account eligibility. A platform's access and region restrictions still apply, and a route selection is not a guarantee of availability. Domains and shared infrastructure not explicitly covered by the catalog, and traffic without a recognized destination hostname, follow the original profile; no catch-all local service rule or automatic regional fallback is added.

The mainland service entries are intentionally restricted to primary product domains and published product subdomains. Shared infrastructure such as `qq.com`, `alicdn.com`, `bytecdn*`, and broad `163.com` is not included.

| Stable ID | Domain scope | Official product/domain reference (checked 2026-12-27) |
| --- | --- | --- |
| bilibili | bilibili.com | [Bilibili](https://www.bilibili.com/blackboard/aboutUs.html) |
| douyin | douyin.com | [Douyin help](https://www.douyin.com/help) |
| baidu | baidu.com | [Baidu](https://www.baidu.com/index.html) |
| tencent_video | v.qq.com, video.qq.com | [Tencent Video service agreement](https://rule.tencent.com/rule/399ab3d0-4989-4f34-9d7b-99c579b4cbdf), [Tencent security product domain scope](https://security.tencent.com/index.php/blog/msg/337) |
| tencent_social | weixin.qq.com, wx.qq.com, im.qq.com, qzone.qq.com | [Tencent WeChat domain reference](https://meeting.tencent.com/support/topic/1929/), [Tencent QQ domain scope](https://security.tencent.com/index.php/blog/msg/338) |
| hongguo | hongguoduanju.com | [Hongguo](https://hongguoduanju.com/) |
| deepseek | deepseek.com | [DeepSeek](https://www.deepseek.com/en/), [DeepSeek app/API docs](https://api-docs.deepseek.com/news/news250115/) |
| alibaba | taobao.com, tmall.com, 1688.com, alibaba.com | [Alibaba platform agreement](https://terms.alicdn.com/legal-agreement/terms/suit_bu1_tmall/suit_bu1_tmall202112081624_58430.html) |
| iqiyi | iqiyi.com, pps.tv, ppstream.com | [iQIYI service agreement](https://www.iqiyi.com/common/loginProtocol.html) |
| youku | youku.com | [Youku](https://www.youku.com/) |
| migu | miguvideo.com (video only) | [Migu Video](https://www.miguvideo.com/p/text/aboutUs) |
| netease | music.163.com (music only) | [NetEase products](https://ir.netease.com/zh-hans/company-overview/products) |
| xiaohongshu | xiaohongshu.com | [Xiaohongshu agreement](https://oa.xiaohongshu.com/h5/terms/ZXXY20220316001/-1) |

The `google` pack continues to match exact hosts only: `www.google.com`, `google.com`, `accounts.google.com`, `mail.google.com`, `maps.google.com`, `www.google.co.jp`, `www.google.com.hk`, `play.google.com`, and `drive.google.com`. There is no broad Google or Google APIs suffix, and its scope remains separate from the AI and video entries. DeepSeek has its own pack, not part of the AI default.

These references establish product domain identity; they do not claim complete network coverage. Shared CDNs not explicitly listed, mobile API domains not verified as product-specific, and IP-only traffic inherit the original subscription behavior.

## User-configured exact websites

A custom website is separate from the fixed service library. Add a syntactically valid bare
DNS hostname such as `www.example.com` and explicitly choose a verified target.
This feature is local to the active profile and limited to 32 custom hosts. The
canonical wire ID is `website:<host>` with lowercase ASCII host labels. URL,
port, path, query, wildcard, IP literals and reserved local/test names are rejected.
It matches only the exact hostname, not sibling hosts/subdomains or their IP
addresses. It does not perform DNS discovery, infer extra domains, or alter
regional restrictions or traffic charging. Syntax validation is not a DNS
lookup, ownership check, or claim of reachability. An original pre-MATCH rule always
has priority. Within the local supplement an exact custom website rule precedes
an otherwise matching service/default binding. Remove it using Follow
subscription, or offline recovery if the profile cannot connect. The website's
hostname is stored only as part of the local route policy and its required
core/UI identity/readback; no remote icon or search request is needed. Normal
traffic diagnostic logs may independently record hostnames of actual requests,
subject to their existing privacy and export controls.

## Independent AI and video services

The previous `ai` and `streaming` wire IDs remain valid as explicit user-saved **AI default** and **Video default** (AI 默认 / 流媒体默认). A previously saved valid category binding retains the exact same domain scope when none of its children is explicitly configured. The six independently selectable services split those two previous packs; they add **no new domain names or match modes**. The core emits only leaf rules, never overlapping category and leaf rules for the same destination.

| Independent ID | Parent default | Domain scope and match type |
| --- | --- | --- |
| openai | ai | Suffix: openai.com, chatgpt.com, oaistatic.com, oaiusercontent.com |
| claude | ai | Suffix: anthropic.com, claude.ai |
| gemini | ai | Exact hosts: gemini.google.com, aistudio.google.com, generativelanguage.googleapis.com |
| youtube | streaming | Suffix: youtube.com, youtu.be, youtube-nocookie.com, googlevideo.com, ytimg.com |
| netflix | streaming | Suffix: netflix.com, nflxvideo.net, nflximg.net, nflxext.com, nflxso.net |
| disneyplus | streaming | Suffix: disneyplus.com |

A suffix entry covers that domain and its subdomains, not other similarly named domains. An exact-host entry covers only the specified host. The AI default covers **only** the three AI children above, not all services listed in the AI browsing category. Likewise the video default covers only YouTube, Netflix and Disney+, not every media service. Other services (such as DeepSeek, Perplexity, TikTok and Prime Video) remain independently configured.

Examples of local inheritance (before considering original profile rules):

| Category default | Explicit child | Effective local binding |
| --- | --- | --- |
| Not set | Not set | Follow subscription (no local binding) |
| Target A | Not set | Inherit target A |
| Target A | Target B | Use target B for this child only |
| Target A | Clear target B | Return to inherited target A |
| Clear target A | Target B | Keep target B for the child; siblings without explicit bindings follow subscription |

There is no separate per-child exclusion marker for bypassing a saved default. If a child should follow the subscription while its siblings retain a common target, remove the category default and save individual choices for only the desired siblings. Nothing is changed automatically. Every explicit saved binding is still validated, even a category whose children all have explicit overrides; if it is stale, remove or reselect it.

The catalog retains all 86 prior IDs and adds the six new IDs (92 IDs: 90 independent leaf scopes and two default categories). The same 156 exact-host/suffix patterns remain in the leaf union. Existing policy files do not need an automatic migration or rewrite; historical unverified bindings still cannot activate without renewed explicit selection. New child bindings require a client that understands those IDs; before downgrading to an older client, remove the new child bindings using a supporting client to avoid an unsupported saved policy.

## Additional opt-in product packs

All other packs retain their original identifiers, match scopes and independent opt-in behavior. Entries with no explicit selection continue to follow the subscription. These are conservative product-domain suffixes, not comprehensive endpoint inventories; the links identify the main service, not proof of every endpoint. Generic shared hosting/CDN domains stay outside the catalog.

| ID | Service | Scope | Product site |
| --- | --- | --- | --- | --- |
| microsoft | Microsoft / Outlook / Office | microsoft.com, office.com, office365.com, outlook.com | https://microsoft.com/ |
| apple | Apple / iCloud | apple.com, icloud.com | https://apple.com/ |
| github | GitHub | github.com, githubusercontent.com | https://github.com/ |
| gitlab | GitLab | gitlab.com | https://gitlab.com/ |
| huggingface | Hugging Face | huggingface.co | https://huggingface.co/ |
| perplexity | Perplexity | perplexity.ai | https://perplexity.ai/ |
| grok | Grok / xAI | grok.com, x.ai | https://grok.com/ |
| mistral | Mistral AI | mistral.ai | https://mistral.ai/ |
| poe | Poe | poe.com | https://poe.com/ |
| cursor | Cursor | cursor.com | https://cursor.com/ |
| telegram | Telegram | telegram.org, t.me | https://telegram.org/ |
| whatsapp | WhatsApp | whatsapp.com, whatsapp.net | https://whatsapp.com/ |
| facebook | Facebook | facebook.com, fbcdn.net | https://facebook.com/ |
| instagram | Instagram | instagram.com, cdninstagram.com | https://instagram.com/ |
| x_twitter | X / Twitter | x.com, twitter.com, twimg.com | https://x.com/ |
| reddit | Reddit | reddit.com, redd.it | https://reddit.com/ |
| discord | Discord | discord.com, discord.gg | https://discord.com/ |
| signal | Signal | signal.org | https://signal.org/ |
| linkedin | LinkedIn | linkedin.com | https://linkedin.com/ |
| tiktok | TikTok | tiktok.com | https://tiktok.com/ |
| spotify | Spotify | spotify.com, scdn.co | https://spotify.com/ |
| twitch | Twitch | twitch.tv, ttvnw.net | https://twitch.tv/ |
| prime_video | Prime Video | primevideo.com | https://primevideo.com/ |
| hbo_max | HBO Max | max.com, hbomax.com | https://max.com/ |
| hulu | Hulu | hulu.com | https://hulu.com/ |
| steam | Steam | steampowered.com, steamcommunity.com, steamstatic.com | https://steampowered.com/ |
| epic | Epic Games | epicgames.com | https://epicgames.com/ |
| xbox | Xbox | xbox.com | https://xbox.com/ |
| playstation | PlayStation | playstation.com, playstation.net | https://playstation.com/ |
| nintendo | Nintendo | nintendo.com, nintendo.net | https://nintendo.com/ |
| zoom | Zoom | zoom.us, zoom.com | https://zoom.us/ |
| slack | Slack | slack.com | https://slack.com/ |
| notion | Notion | notion.so, notion.com | https://notion.so/ |
| dropbox | Dropbox | dropbox.com, dropboxusercontent.com | https://dropbox.com/ |
| amazon | Amazon | amazon.com | https://amazon.com/ |
| ebay | eBay | ebay.com | https://ebay.com/ |
| paypal | PayPal | paypal.com | https://paypal.com/ |
| wikipedia | Wikipedia / Wikimedia | wikipedia.org, wikimedia.org | https://wikipedia.org/ |
| qwen | Qwen | qwen.ai | https://qwen.ai/ |
| kimi | Kimi / Moonshot | kimi.com, moonshot.cn | https://kimi.com/ |
| doubao | Doubao | doubao.com | https://doubao.com/ |
| yuanbao | Tencent Yuanbao | yuanbao.tencent.com | https://yuanbao.tencent.com/ |
| zhipu | Zhipu / ChatGLM | bigmodel.cn, chatglm.cn | https://bigmodel.cn/ |
| kuaishou | Kuaishou | kuaishou.com | https://kuaishou.com/ |
| weibo | Weibo | weibo.com, weibo.cn | https://weibo.com/ |
| zhihu | Zhihu | zhihu.com | https://zhihu.com/ |
| douban | Douban | douban.com | https://douban.com/ |
| mango_tv | Mango TV | mgtv.com | https://mgtv.com/ |
| qq_music | QQ Music | y.qq.com | https://y.qq.com/ |
| kugou | Kugou Music | kugou.com | https://kugou.com/ |
| kuwo | Kuwo Music | kuwo.cn | https://kuwo.cn/ |
| jd | JD | jd.com | https://jd.com/ |
| pinduoduo | Pinduoduo | pinduoduo.com, yangkeduo.com | https://pinduoduo.com/ |
| meituan | Meituan / Dianping | meituan.com, dianping.com | https://meituan.com/ |
| eleme | Ele.me | ele.me | https://ele.me/ |
| alipay | Alipay | alipay.com | https://alipay.com/ |
| amap | AMap | amap.com | https://amap.com/ |
| didi | DiDi | didiglobal.com, didichuxing.com | https://didiglobal.com/ |
| ctrip | Ctrip | ctrip.com | https://ctrip.com/ |
| fliggy | Fliggy | fliggy.com | https://fliggy.com/ |
| railway_12306 | China Railway 12306 | 12306.cn | https://12306.cn/ |
| wps | WPS Office / KDocs | wps.cn, wps.com, kdocs.cn | https://wps.cn/ |
| feishu | Feishu | feishu.cn | https://feishu.cn/ |
| dingtalk | DingTalk | dingtalk.com | https://dingtalk.com/ |
| tencent_meeting | Tencent Meeting | meeting.tencent.com | https://meeting.tencent.com/ |
| alicloud_drive | Aliyun Drive | aliyundrive.com, alipan.com | https://aliyundrive.com/ |
| quark | Quark | quark.cn | https://quark.cn/ |
| xunlei | Xunlei | xunlei.com | https://xunlei.com/ |
| huawei | Huawei | huawei.com | https://huawei.com/ |
| xiaomi | Xiaomi | mi.com, xiaomi.com | https://mi.com/ |

## Service picker

The 92 wire IDs are grouped into AI, media, social, games, work, shopping and
daily services; the common tab is a fixed starter list (not a usage tracker).
The configured tab lists explicit saved supplements; the catalog views also show
whether a child inherits its category default. Search spans the entire catalog
independently of the current tab. Offline recovery continues to expose only
previously configured entries, so inherited selections cannot be cleared as
though they were separately stored choices. Filtering/searching does not change
routing or policy.
