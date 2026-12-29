# Android Magisk 管理界面和共享服务控制（P0 设计候选）

## 1. 目标、基线、边界

用户确认三层架构：**同一 Rust 共享核心 → 各平台 host adapter API → 统一 UI / 组件**。WebUI 尽量共用同一静态资源，新平台只以薄原生壳承接系统权限、通知、窗口、托盘、文件选择和安全本地确认。现有 Go/Mihomo 与 Rust/Meow Android ARM64 两个 APK 共用的原生页面、包名 com.lxseek.alpha、业务功能、VPN 权限及发布流程不变，不重写整个 App，不把 APK 已有配置侧改造成 root 模块。

本轮基线：经远端 HEAD 验证 main d53c8dce795039f745b96f80fbc16d415548bd19，提交 Hide home traffic ranking until real positive traffic exists。Surfing 对照：GitMetaio/Surfing main b9d6fc2c2be2427561e74de8725b4cbe364b6741（2026-12-29 06:47+08:00）。只读源码和公开 UI 参考图；未安装 SurfingTile、未执行 root 脚本、未更改联网配置，未构建 Magisk 模块或实际 WebUI。本文件的界面草图不是截图、不是已实现产品。

**P0 能力边界**：只建立本机可信管理界面、只读真实状态，以及有明确用户确认的启动／停止。没有公共 API、LAN 访问、root shell Web 接口、任意文件功能、代理自动改写、配置热重载、自动修复或自动升级。没有已验证 P0 host 时，界面明确“管理服务未连接／尚不支持”，禁止假装运行。

## 2. Surfing 的实际可借鉴信息

| 证据（固定提交） | 实际观测 | 我们保留／舍弃 |
| --- | --- | --- |
| webroot/index.html:1–5 | 单个本地 Web 入口，跳转固定 loopback 的内核 UI。仓库未包含该实际 dashboard 源码；Zash目录为占位。 | 借鉴一个易找入口；改为自有静态管理界面，停机时仍可打开，不跳转私有内核 controller。不能宣称复用了 Surfing/Zash 前端。 |
| README_CN.md:88–99、108–112 | 首次订阅配置后启动；有配置覆写、手动刷新失败订阅、WebView兼容提示；模块控制、磁贴。 | 保留“先有配置再启动”的可诊断路径；P0订阅只读，不让UI写任意文件。磁贴将来走同host，不能执行shell或由本地缓存表示连接。 |
| README_CN.md:133–141、203–226 | 更新前备份配置和订阅，伴随独立 SurfingTile App（Android10+、需root、利用Clash API）。 | 借鉴配置版本与数据保留；不复制APK、未知Web资源或带凭据的备份。普通APK继续原签名升级，未来模块升级单独验收。 |
| README_CN.md:179–188 | 文档提到面板管理和LAN访问。 | P0完全本机，绝不复制开放LAN默认设置或未鉴权HTTP接口。 |
| docs/control-commands.md:11–24、30–74、91–109、284–311、361–370 | 总开关和核心进程/规则生命周期不同；状态文件是实现信号；核心API下线仍可能处于规则清理收尾。 | **最重要的借鉴**：UI停止成功必须是 owned core termination AND owned resources cleanup 确认；不是某个PID、API不可达、文件标记或核心active布尔。P0不公开这些低级操作、不照搬系统规则命令。 |
| folder/preview/preview-1.png（实际查看） | 概览卡包含模块标识、运行状态、运行时长、入站、IPv6，停止/重启/重载，配置/日志/面板快捷入口，延迟、上下载和连接趋势。 | 保持第一屏状态+一个主要动作+配置/日志/诊断。取消P0重启/重载常驻按钮；不从状态文案猜地址/延迟/入站/IPv6，未测隐藏。 |
| folder/preview/preview-2.png（实际查看） | 代理页为服务/组卡片网格、有品牌图标和组类别、胶囊元信息、底部导航。 | 借鉴紧凑信息结构，但分清原组/节点/本地分流；复用当前代理地区分类，真实读回当前节点/候选而不是从截图数字猜测速。 |
| folder/preview/preview-3.png（实际查看） | 更多设置按常规/其他列表收纳（服务检查、主题、语言、端口、磁贴、统计）。 | 借鉴常用/高级分组；P0只本机身份、权限、诊断与显示设置，禁暴露端口、任意脚本、网络规则手动控制。 |
| folder/preview/preview-4.png（实际查看） | 关于页集中系统信息、诊断反馈；公开截图使用装饰性图像。 | 只复用信息层级，不复制图像、品牌、设备/账户值或个人信息。诊断脱敏，主动导出才提供文件。 |

固定参考链接：[README_CN](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/README_CN.md)、[本地Web入口](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/webroot/index.html)、[控制说明](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/docs/control-commands.md)、[四张UI参考图目录](https://github.com/GitMetaio/Surfing/tree/b9d6fc2c2be2427561e74de8725b4cbe364b6741/folder/preview)。它们不证明当前 Surfing 真机行为；本项目也未验证该模块的安装、运行或升级。

## 3. 三层共用与两个现有APK的边界

~~~
WebUI / Native UI（同一语义、同一设计token、复用组件和DTO）
 ┌─────────────────────────────────────────────────────────┐
 │ 概览状态 / 代理组 / 订阅配置 / 设置诊断 / 已验证回执     │
 └─────────────────────────┬───────────────────────────────┘
       仅本机身份+typed request/receipt，不给页面root
 ┌─────────────────────────▼───────────────────────────────┐
 │ 各平台 Host Adapter：授权、身份、生命周期、证据绑定    │
 │ Android现有Binder/VpnService | Magisk专用宿主（候选）    │
 │ Linux systemd / Windows SCM / macOS 等未来原生薄壳       │
 └─────────────────────────┬───────────────────────────────┘
      shared lifecycle / control / profile contract
 ┌─────────────────────────▼───────────────────────────────┐
 │ Rust共享核心及安全控制domain（Meow固定版本）             │
 │ 原Android Go/Mihomo独立维护，不因Rust改用Go兜底          │
 └─────────────────────────────────────────────────────────┘
~~~

1. **核心/服务合同**：现有 platform/rust-control 是纯候选，v1 只接受 ReadStatus、mode、经验证的 selector 变更；plan→trusted human approval→apply→actual readback、epoch/generation/CAS、幂等、失败锁定等可以共用。**当前没有已集成的 Magisk host、浏览器 listener 或允许Start/Stop的方法**。P0 lifecycle start/stop 需在独立新 schema 中定义，再实现和验证 host adapter，不把未知命令编码成 v1 自定义方法，不假装已有 API。
2. **平台 host**：各OS自行承担实际生命周期、私有目录、权限、资源清理、通知/窗口/托盘、文件选择。Android两个APK仍是原生界面 + 已有 Binder/VpnService；Magisk作为未来独立分发形态，用户明确授权后才使用本机root管理器专用宿主，不请求给普通APK新增root，不在两宿主间自动切换、不允许同时启动竞争同一套资源。其他平台各自实测后才提供能力。
3. **共用WebUI组件**：未来从独立自有 web-ui 静态包生成同一套 CSS/JS组件与无外网依赖字体/图标，host适配只更换本机transport，不重新编写每个平台页面。候选目录可分 app-shell、design-tokens、status-card、proxy-list、profile-list、diagnostic-list、confirm-dialog、receipt-reducer。复用 DTO/错误码/本地化/可访问性/空态测试；平台权限、文件选择、安全确认、通知/窗口/托盘必须由原生薄壳执行。现有两个APK继续用原Android UI，不要求重写成WebView；共享语义和组件设计token优先，原生页面通过现有资源与适配器保持一致。桌面参考Sparkle，面具模块参考Surfing，两者各自专用功能由host capability决定，不复制另一平台菜单或假装支持。
4. **无通用root bridge**：管理器的本地页面只允许调用明确枚举的 broker API；不得把通用 exec/su/sh、任意路径读写、system settings、native controller token/原始HTTP路径、文件URI或任意脚本能力暴露给页面。P0页面静态本地打包，优先可信模块管理器明确受限IPC；不能安全验证本机调用者/页面origin时，禁用操作、只读未知或不暴露服务。若未来使用本机HTTP，认证同源、短时session/Origin/Host、CSRF、重放防护及限幅必须先独立验收；不公开新端口或远程访问。可信人类确认发生在宿主，不由网页字符串/订阅内容/远程服务自动批准。

## 4. 页面结构及可实现草图

沿用现有 UI-DESIGN-SYSTEM：浅色白/浅灰、深色炭黑；16–20dp边距，16–20dp卡片圆角，8–12dp间距，48dp真实触控，1.0/1.3/1.5字体，320/360/393/412dp与桌面自适应。高对比主操作，绿色只表示真实已验证ready；未知灰色，失败红/待确认橙并配文字。避免装饰性渐变和运行中的持续动画。只对新Magisk/未来Web形态提供依真实capability生成的导航（可用时最多概览、代理、订阅、设置四个一级入口；不支持的页面/动作不显示）；现有Android APK首页保留132dp圆形连接按钮、规则/全局文字切换和既有布局，不新增重复入口。

### A. 概览（P0 首屏）

~~~
┌────── Rust 控制台 ────────────── 设置 ┐
│ 本机·Magisk候选      Meow / 版本—    │
│ ┌─────────────────────────────────┐  │
│ │  ○ 未启动                       │  │
│ │  配置：演示订阅（已验证）        │  │
│ │  核心：已停止  接入：已清理      │  │
│ │  当前运行时间：—                │  │
│ │             [ 启动服务 ]         │  │
│ └─────────────────────────────────┘  │
│ 当前模式 —        运行代次 —         │
│ [ 订阅配置 ]    [ 日志/诊断 ]         │
│ 活跃连接：—      ↑ —       ↓ —      │
│ 最近状态：尚未开始；点击启动          │
│                                       │
│    概览       代理       订阅     设置 │
└───────────────────────────────────────┘
~~~

上图合成状态：真实未启动且已清理证据时允许显示“未启动”；host未连接则显示“无法确认服务状态”，启动按钮禁用。点击启动先显示本机确认（当前已验证配置、实际影响范围、权限），然后显示“启动中”，直到内核与接入所有权同时验证成功。运行状态仅保留 [停止服务] 主入口，不并列几个含义相近的动作。停止确认说明会中断现有连接；核心退出但资源仍清理显示“停止中”，残留异常显示“未完全停止，需检查”，不得因为API下线/PID不可见就显示正常停止。P1才考虑重启或重载：重启应先完全停止再启动；重载是独立提交新配置且实际生效，不混淆或恢复无授权状态。当前Rust Android配置变更需重新连接时明确提示，不假热重载。

连接实时计数、上传/下载、内存、入站方式、IPv6、运行时长只有host明确可证的值才显示；未知以—而非0，实际零流量与未采样不同；仅有正向真实流量后才显示排行，不新增后台公网探测或持久连接历史。耗时来自同一owner epoch单调时间，不由页面计时推算启动。PID不是主状态；只有该host能证明进程属于本次owner（pid + identity/starttime/句柄）才在高级诊断展示，否则“无法读取”，不显示0或猜测进程。

### B. 代理（P0 只读，P1 按真实 capability 启用选择）

~~~
┌────── 代理 ─────────────── 搜索 ┐
│  规则  /  全局    （只读当前真实模式） │
│  全部  香港  日本  美国  台湾         │
│  ┌──────────────┐ ┌────────────────┐  │
│  │ 日本1       ✓ │ │ 香港2          │  │
│  │ HY2      —   │ │ VLESS       —  │  │
│  └──────────────┘ └────────────────┘  │
│  当前线路：—（没有已验证执行时）      │
│  概览       代理       订阅     设置    │
└───────────────────────────────────────┘
~~~

地区列表严格与当前代理页同一共享分类和实际叶节点快照，不创造新地区、未验证出口或假候选。服务组与叶节点类型显式区分。P0若不支持读取catalog就隐藏代理tab；支持但当前无已确认catalog则显示“暂无可验证代理配置”。mode/selector写入、测速仅在未来受控host真实支持时显示相应动作。分流入口也需能力真实支持才显示，仍按原Rule-only独立页面；地区自动、固定节点、原selector分开，只有真正同地区sticky failover native路径验证后才支持地区写入；不可隐藏跨地区fallback或把网站测速失败当节点offline。P0不导出单节点凭据或二维码。现有AndroidAPK仍保留原功能，不因Magisk P0只读而删减。

### C. 订阅配置（P0 只读原有效配置，P1 typed import/update）

~~~
┌────── 订阅 ──────────────────────┐
│ 当前配置                          │
│  演示订阅                   已校验 │
│  20 / 500 GiB（示意）              │
│  ━━━━━──────────────── 4%       │
│  到期：—       最近验证：—        │
│                                   │
│ 配置来源    本地已确认配置          │
│ 原始配置未改动                     │
│ 状态：尚未载入 / 已载入 / 验证失败  │
│                                   │
│ 概览      代理      订阅      设置  │
└───────────────────────────────────┘
~~~

以上数字仅排版示意，实际没有订阅流量头/已确认套餐/到期字段则隐藏，不以配置名、域名、邮箱冒充套餐名。P0不支持profile目录读取时不显示订阅tab；支持才读取host提供的脱敏profile目录及真实active/last-valid版本；没有配置时提示“请在受支持的本机方式添加有效配置”，不从未知路径读取，也不自动联系订阅网站。P1再接入显式选择的URL或原生安全文件选择，用户提供源在host中受权限保存，不进入通用API/日志/URL参数；严格解析、检查兼容性、展示脱敏错误编号、原配置验证成功才替换/激活；网络失败保留上份有效配置，保存后是pending直到真实启动/load readback，不把文件写入当ready。恢复默认/删除/切换需有CAS及范围确认，按profile/engine隔离。

### D. 设置和诊断（P0）

~~~
┌────── 设置 ──────────────────────┐
│ 常规                              │
│   开机恢复       已开启（合成示意）│
│   外观           跟随系统          │
│   语言           简体中文          │
│ 诊断                              │
│   服务状态       查看              │
│   本机权限       未确认            │
│   最近错误       查看脱敏事件       │
│   日志           有界本机日志       │
│ 关于                              │
│   Engine / ABI / Build / Schema    │
│   支持能力与未验收边界             │
│                                    │
│ 概览      代理      订阅      设置   │
└───────────────────────────────────┘
~~~

开机恢复只有host实际支持读该设置且返回已确认值时才展示，未实现则不显示该菜单。用户要求默认开启但可关，仍必须区别“恢复偏好”和“以前已成功且授权的真实运行”，P0不自动首次启动或做额外权限请求。系统权限拒绝/撤销、设备不支持、无合格profile时显示原因，不用root命令绕过。日志页读取有界脱敏事件/错误码、当前owner代次；清空/导出未来需独立-明确授权能力，不能从Web读取任意路径。不加端口、LAN共享、隐藏应用、系统DNS、防火墙、自定义脚本、任意网络配置等P0控件。原生权限/通知/系统窗口由宿主薄壳处理，主题语言等纯UI本地设置可独立保存。

## 5. Capability 矩阵：共用组件，不强行同功能

桌面参考已固定审查的 Sparkle（xishang0128/sparkle 1e273800347bc69c22791ac04fe4001f7de91d67，见 docs/SPARKLE-PLATFORM-DESIGN-REVIEW.md）：实际有独立desktop renderer/preload/主进程、profiles/proxies/rules/connections、系统代理/PAC/DNS/TUN等页面与托盘/平台管理。Surfing参考是Android有root的模块宿主、总开关与实际核心/接入/清理状态，二者的系统接管方式不同。仅参考公开行为和设计，不复制Sparkle GPLv3代码、SurfingTile APK或其他未知界面资源。

| 功能区 | 通用UI/服务合同 | Desktop（Sparkle式原生壳） | Android Magisk Root（Surfing式独立host） | Android APK/VPN（既有Go/Rust） | Linux Headless / 浏览器 |
| --- | --- | --- | --- | --- | --- |
| 概览与服务生命周期 | readStatus、active owner/配置、真实启动停止回执 | 系统服务/应用生命周期由平台适配，托盘触发同API | 模块/宿主/实际核心和接入清理分别展示；P0仅明确Start/Stop | 原条件系统VPN授权、132dp连接圆圈、原有连接/断开 | 本机服务状态与显式启停，同一WebUI/CLI，无桌面依赖 |
| 订阅/配置与代理 | verified profile catalog、mode/selector、测速、连接/日志、有界回执 | 通用组件；有验证能力后提供配置管理 | P0只读真实配置/组，写入以后另验收 | 原有功能保持，按引擎实际支持（Rust候选gate不打开） | 通用目录及受控管理，无浏览器任意文件访问 |
| 系统代理/PAC | 非共享默认能力 | 独立OS适配并实际恢复验证；有能力才显示 | 不显示 | 不把OS proxy/PAC平移进VPN界面 | 不显示桌面系统代理菜单 |
| 窗口、托盘、全局快捷键等 | 不进入Rust核心 | 原生薄壳+本机事件，真实系统支持才出现 | 无桌面窗口/托盘，独立管理器/磁贴以后验收 | 原生Android notification/TileService，已有权限边界 | 无GUI、无托盘、无窗口菜单 |
| Root模块/网络接管 | 只共享状态/接入责任及实际清理结果 | 非root模块产品，不显示 | 仅有真实受权host才展示模块状态；未来专属接入、模块升级、兼容诊断分开设计；P0不提供系统规则编辑或LAN控制 | 绝不借共享层加root模块命令 | systemd等服务管理，不展示Android模块开关 |
| VPN / Android App分流 | 共享typed路由与状态模型；身份平台专属 | 进程/应用身份须实际平台验证，不能冒充Android package/UID | root身份/应用范围特性后验，P0没有 | VpnService权限、TUN/socket protect、已确认app包+UID+签名、scope；真实功能按engine展示 | 不显示Android应用安装身份，网页/域名等通用策略以后验证 |
| 开机恢复、更新与权限 | 期望态与实际运行态分离，用户可关闭，真实版本/签名/许可/回执 | 每OS实际启动服务/升级/签名薄壳 | 管理器授权、明确安装/升级与旧状态验证；不能依据文件标识伪称 | 现有系统恢复授权与同引擎APK更新 | 本机服务manager/受限管理；不自动公开远程Web |

Capability清单来自当前**实际host adapter+active engine+当前用户授权+generation**，不是客户端猜测操作系统或设备类型。推荐严格的型别化 capability registry（key版本与只读/写操作分离）：unsupported或无授权的专属功能不显示菜单/按钮、不可从深链访问；当前支持但临时不满足条件（如正在启停、配置缺失、网络代次不符、尚未授予系统权限）才显示其正常入口的禁用状态、明确原因及安全下一步。对普通用户无需列出一长串尚未开发功能；About只提供精简已确认产品/构建和能力边界。首次未连接host时只有可信入口与真实状态；绝不靠平台标签判定功能。Capability随owner/profile/engine代次变更立即更新，不缓存失效权限。

## 6. 按实际 viewport 响应式，而不是设备种类

- 同一套 semantic 页面树、同一状态 store/route/operation receipt和同一静态WebUI：手机竖屏/横屏、桌面缩窄窗口、Android多窗口、Linux headless 通过本机浏览器，均根据实际内容容器 CSS px（结合字体缩放）决定布局，移动端不按 user-agent 或 OS 切另一套页面。既有Android原生页面按实测 dp宽度应用同一设计token，保留原生手势/系统边距和导航习惯。
- 窄容器 <600 CSS px：单列卡片和列表；底部固定自适应导航，只显示现有capability页面；详情通过同一页面路由或聚焦的sheet展开，主动作优先可见。320px和1.5倍字体时允许两行标题/堆叠数值，不能压缩触控区、裁掉错误原因、让按钮被sticky nav遮住。
- 中间 600–899px：同一DOM/组件按实际可用宽度自适应排列，必要时单列；有足够可读列宽才显示两列卡片和内联详情，导航按容器溢出/内容宽度切换，而不依据“平板”标签。窗口横竖变换时保留已选择项、滚动锚点、搜索、输入草稿、当前operation和真实状态。
- 宽容器 ≥900px：侧栏导航 + 主区域；足够容器宽度下主区域左侧列表/概览、右侧详情/诊断（最小可读宽度，例如列表320、详情300加边距）。再缩窄时详情返回同一route/drawer，不创建重复DOM或重复请求，不丢失选中/焦点。宽屏也保持可读最大内容宽度，不无意义拉满卡片。Chrome/Safari/Edge/支持的AndroidWebView实际浏览器宽度验收。
- 所有布局共享16–20边距、8–12间距、至少48px/dp触控；font rem/sp遵循系统设置，1.0/1.3/1.5及200%浏览器zoom需合理换行：单位和数字制表宽度，长节点末尾编号保留，当前状态文字不能仅用颜色。支持键盘Tab/Shift-Tab、Enter/Space激活、Esc关闭非关键弹窗，清晰focus ring、aria-live真实状态；禁用/未知必须可解释。导航/弹窗焦点、screen reader、RTL/中文和长文案都需验证。
- 软键盘快速弹起/收起时依据 visual viewport/IME实际高度、safe-area inset与滚动容器调整，保证订阅输入/确认按钮与错误可见；横屏高度不足时页面滚动而不是整屏卡片挤压。保持单数据源，切换布局不重复发start/stop、不重新创建订阅请求；离开页面停止不必要采样/动画（尊重reduced-motion）。
- 质量矩阵：宽度320/360/393/412/600/768/900/1024/1440，短高横屏(如 viewport 640×360)、小窗341×600、浏览器zoom/字体1.3/1.5及200%、日/夜色。每组合检查菜单真实能力过滤、主按钮、键盘、滚动锚点、详情布局、动态状态更新、网络断连/重新连接、无横向溢出（横向地区chips是明确可滚内容，不是整个页面溢出）。设备/浏览器运行尚未实测，本轮草图与布局规范不是截图验收。

## 7. P0 Host Adapter API 候选（不是现有服务）

新增严格独立生命周期 schema，例如 HostLifecycleV1；与现有 platform/rust-control 版本分层。真实host能力缺失时返回 unsupported，不能通过任意command字符串或Web JS bridge执行。所有ID由host铸造，绑定actual observation且过期；readonly也需要可信本地调用者。

只读状态示意：

~~~
{
  "version": 1,
  "method": "read_host_status",
  "status": {
    "host": "magisk",
    "engine": "rust",
    "scope": {"owner": "<opaque>", "generation": "4", "stateVersion": "12"},
    "desired": "stopped",
    "phase": "unknown",
    "process": "unknown",
    "networkAttachment": "unknown",
    "cleanup": "unknown",
    "profile": {"status": "verified", "id": "<opaque>", "revision": "3"},
    "mode": null,
    "observedAtMonotonic": "<counter string>",
    "capabilities": {"read": true, "start": false, "stop": false}
  }
}
~~~

上述纯JSON样例不是实测状态。host实际Observation由受信任adapter构造，不能反序列化网页声称的scope/process/ready/permission。大计数以十进制字符串无损传输。Read操作禁止启动、恢复、修复、清理、测速、下载或执行命令。P0写操作只有 plan(Start) 和 plan(Stop)，随后可信本机确认 → apply（带exact expectedScope、immutable plan、approval、idempotency key）→ verify（读取关联operation receipt）。页面没有“批准”任意 wire 操作，可信host本机确认产生一次授权。Root能力仅供明确受权宿主内部实现；UI不含root shell、raw path/controller endpoint、文件系统浏览、任意方法名、脚本/参数字段。

| 页面元素 / 动作 | host真正需要读取/验证的证据 | 当前 Android 可复用边界及P0决定 |
| --- | --- | --- |
| 已安装模块/可运行宿主 | 受控host存在、版本/engine/ABI与自身身份核验；安装和授权各自状态 | 已有APK安装信息不是模块宿主证据；Magisk adapter未来实现，未找到显示unknown/unsupported |
| 运行中 / Ready | 真实同owner core readiness+active profile identity/revision+generation，owned网络接入已建立、必要授权有效 | StatusProvider.readySnapshot、ServiceReadiness、TunService 的附着/加载/失效机制；Rust native private controller鉴权仅host使用。模块需自己真实运行证据，不能用PID/global标记 |
| 已停止 | 本次owned core已退出、控制状态已结清及host拥有的资源清理验证成功 | Android ServiceReadiness.quiesce/release、TUN cleanup实际回执。模块的API下线≠清理完成；失败在stopping/cleanup_failed或unknown，不假称已停。 |
| 启动请求 | 当前可信服务状态clean、有效配置、权限/所有权可申请、用户明确确认；无其他竞争宿主/不明残留 | Android已有MainActivity→系统VPN授权→TunService，保持不变；Magisk仅明确已授权host动作，拒绝直接root命令、并发双VPN/双宿主或未识别PID。 |
| 停止请求 | exact ownerepoch+generation和真实owned resources；实际完成后verified receipt | 用户手动停覆盖自动恢复意图、撤销后不得重复拉起；只清自有资源，不杀系统/其他服务。 |
| 当前模式 | 同generation真实 queryTunnelState（或实际已鉴权Rust readback） | IClashManager.queryTunnelState；纯domain现有mode操作将来可接，但P0只读。 |
| 流量和连接 | 真实累计/速率采样、scope、fresh/complete及bound，不能把历史当实时 | queryTrafficTotal、queryActiveTrafficRanking、open/sample/query/close ActiveConnectionView，按实际支持和分页；无模块实际adapter时隐藏。 |
| 地区/节点/组选项 | 当前active group真实leaf/static target身份、可信selector/member目录及同一分类 | queryProxyGroupNames/queryProxyGroup/queryHomeRoute；P0只读。Region sticky未接数据面就显示unsupported，不将filter当分流。 |
| 订阅/配置 | 私有安全仓库中已验证的权限、安全源与配置generation、已选profile与上次成功结果 | IProfileManager.queryAll/queryActive/queryByUUID/hasActiveImportedProfile 的脱敏投影；installUrl/update/commit/setActiveIfCurrent等写操作留P1。 |
| 日志/错误/设置 | 本host bounded typed events，配置实际值/权限，未知就是unknown | DiagnosticJournal、现有日志页面、状态与安全投影；不通过Web原样返回日志/凭据，不任意读取配置。 |
| Web会话 / 磁贴 | 本机authenticated actor、最小capabilities、时效/撤销与共享scope | 现有APK TileService继续；未来磁贴走同一个host生命周期授权，不伪造缓存状态或直接调用root脚本。 |

### 状态和回执机

~~~
unknown/unavailable ──(真实readback)──► stopped_clean or ready
stopped_clean ──(user approved start)──► starting
starting ──(owner+core+config+attachment verified)──► ready
starting ──(rejected / bounded failure)──► failed or unknown
ready ──(user approved stop)──► stopping
stopping ──(owned exit + owned cleanup verified)──► stopped_clean
stopping ──(cleanup incomplete)──► cleanup_failed/unknown
~~~

每次状态快照与operation为具体owner、revision、generation、stateVersion绑定。在角色或profile切换、宿主断连、重启、权限撤销，旧状态/按钮回执不得更新新代次；Busy/Unknown不能被前端超时变为false success。Accepted只代表接收，确认operation实际完成且scope未变才Verified，NoEffect/Rejected需明确理由。重复点击/重放只返回已有receipt，不执行两次；结果未知锁定冲突写操作以等待真正settlement，禁止页面自行重试/强拉服务。停止时未清理完全既不显示ready也不显示已停；保留明确“检查”入口但P0只读，不静默执行修复。

用户看到的错误建议：权限未授权→说明需要正常系统/管理器授权；配置未验证→查看配置页面；已有其他服务占用→只展示冲突并请用户自行决定；启动超时→状态未确认、刷新状态；停止未完全→显示未清理状态和本机诊断；不支持→该宿主能力未提供。固定脱敏错误码和简短中文，不显示账号/Token/原始URL/完整配置、进程命令行或root shell错误全文。

## 8. P0 分阶段验收

- 设计/组件：320/360/393/412dp、浅深、1.0/1.3/1.5字体、长套餐/节点、未登录/未配置/无权限/未知状态；键盘、只读、真实start/stop等待与失败都可读可达。既有APK Home/Proxy/Profiles/Settings/分流、包名和版本行为保持不变。
- Host合成测试：不存在宿主、权限拒绝、未确认配置、其他宿主冲突、启动拒绝/超时/真实ready、停止后核心已退但owned资源残留、完整清理、手动停止不被启动偏好重新拉起；旧epoch、反复点击、过时expectedScope、未知结果和重放全部正确。P0 WebUI开页面不产生start/stop。
- transport安全：可信本机身份、明确host能力、短会话、限幅、拒绝未知方法/畸形请求、跨origin、CSRF及重放，无root shell/raw file/API token; 真实状态未知不变0。静态UI需独立安全本机入口，core停止时仍能读宿主状态。
- Android真实APK回归：系统VPN授权/撤销、TUN附着→ready、断开与cleanup、签名/ARM64/配置升级、真实日志/流量回执；不安装任何竞争模块于用户手机。
- Magisk未来真机：只在用户明确授权的隔离测试设备/模拟器验证宿主安装/启动/停止/卸载/升级和owned resource状态；任何未验证能力标为unsupported。不得复制 Surfing 或 Lucky root安装脚本、系统规则控制或未确认Web API。
- 本轮只读研究和原创界面草图，未构建/安装Magisk、未运行Web控制或Android设备测试，无证据不得宣布平台已支持。下一步建议先独立实现host typed lifecycle/status模型及合成fixture，再在受控设备验收后决定生产接入。
