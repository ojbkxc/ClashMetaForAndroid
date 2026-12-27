# Built-in purpose-routing domain scope (v2)

These are **supplemental**, device-local, opt-in routes. They match the known domain names below only; they do not identify all app traffic or shared CDN/IP endpoints. Subscription rules before the first MATCH keep their priority. Global/direct mode bypasses the rule matcher.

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

The existing international packs remain finite: `google` matches explicitly enumerated hosts (not a broad Google suffix), `ai` matches named AI providers and exact Gemini/Aistudio API hosts, and `streaming` matches known international streaming provider names. DeepSeek has its own pack and is intentionally removed from the generic AI pack.

These references establish product domain identity; they do not claim complete network coverage. Shared CDNs, mobile API domains not verified as product-specific, DNS and IP-only traffic inherit the subscription.

## Additional opt-in product packs

Existing 16 packs retain their original identifiers and match exactly as before. New packs default to following the subscription. These are conservative product-domain suffixes, not comprehensive endpoint inventories; the links identify the main service, not proof of every endpoint. Shared hosting/CDN domains stay outside the catalog (in particular generic cloud infrastructure).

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

The 86 existing wire IDs are grouped into AI, media, social, games, work,
shopping and daily services; the common tab is a fixed starter list (not a usage
tracker) and the configured tab lists saved supplements. Search spans the entire
catalog independently of the current tab. Offline recovery continues to expose
only previously configured entries. Each service shows its receipt state:
loaded supplement, pending verification, inactive, reselect, or unverified.
Loaded means the local supplement was verified by the core, **not** evidence
that any particular connection matched it; existing subscription rules still
take priority. Filtering/searching does not change routing or policy.
