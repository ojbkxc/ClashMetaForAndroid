# Built-in purpose-routing domain scope (v1)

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
