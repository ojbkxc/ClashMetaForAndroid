# Android 双内核逐操作验收与迁移顺序

基线：3426c0c（v2.0.4 / 200049）。与 [Go 管线参考](GO-PIPELINE-REFERENCE.md) 和 [纯 Rust 验收](PURE-RUST-PARITY.md) 并用。这是差距清单与验收计划，不是已通过回执。Go 产品行为为基准，Rust 实现同一用户意图，不要求复制内部结构。使用合成配置、受控本机服务、无用户凭据；保留原订阅、规则、账户、签名、包名、手动选择和 Go 更新渠道。

## P0：基本功能、真实分流和配置生命周期

| 页面/操作 | 基线实际状态 | 必须通过的行为 |
| --- | --- | --- |
| 添加订阅 URL / 更新 / 首次导入 | PureTransfer 关闭连接回退；冷态 RustProfile.read 可能没有系统 DNS。Go HTTP 有连接前地址回退和有界重试。 | 无 VPN 冷进程合法 HTTPS 多地址中首地址不可达、其他地址仍可达；已发请求不得重发，同源/TLS/预算不放宽；系统 DNS 临时验证后恢复，默认外部 VPN 不旁路；原文件/规则保留，失败不损坏旧有效配置。 |
| 首页冷启动连接 | 旧 Rust 使用安装级一次性标记；用户要求每次冷启动默认连接。 | 每个新前台 App 进程在已有有效激活订阅（或首次导入成功）时一次系统 VPN 授权和真实启动；已连接、取消、拒绝、手动停、后台返回、重复事件、旋转均不在同进程反复连接。升级旧安装只在明确打开 App 时同样处理，不修改后台开机/包替换恢复授权。无有效订阅不触发，不固定默认地区。 |
| 代理页测速 | RustControl Selector 缺 testUrl，QuickRouteTestPlan 不派发；Go 有直测和网站测速。 | 每次显式操作发真实测试；并发≤6，真实 ms 和完成状态，无值留空；切配置后旧回执作废。入口 RTT 是独立能力，不能将网站耗时称为入口 RTT。 |
| 自动选择 / 故障转移 | Go patchAutomaticHintMembers 排除有真实叶子的静态自动组的信息行；Rust 原来不排除。 | 自动组选真实节点；原节点定义、手动组、动态组、规则、原字节不变。 |
| 在线更新 / 切换订阅或分流 | ConfigurationModule Rust 拒绝 loaded!=null 重载且停止服务，Go 热重载。 | 验证候选，确认 owner/profile/generation，原子应用或显式受控重连；新配置失败不伪装在线，不覆盖旧有效配置。并发写、服务重建、取消、手动停止回归。持久化≠已生效。 |
| 网站分流 | RUST_PURPOSE_WIRING_ENABLED=false；LocalPurposeRoutes 未接通。local_policy authored() 仅三类域名+MATCH；RustPurposePrepared/Readback 同样窄，无法覆盖合法 GEOIP/CIDR/GeoSite。 | 先扩展原生解析规则有类型证据，包含 no-resolve、src 等；原订阅非末尾规则优先，再网站、应用、原默认，保证顺序；合法 IDNA 和支持的协议一致。92 内置、32 自定义，添加/搜索/修改/独立恢复/全恢复；保存、等待、已加载和失败精确区分。真实 owner、profile、revision、runtimeDigest、rule index/target 回读，离线清除仅精确本地策略，保留 Go 历史。 |
| 应用分流 | LocalAppRoutes / RustLocalPolicyService / 原生 purpose owner 有候选但正式关闭。API29+ UID/签名/用户验证；进程解析 off 必须尊重。 | 两个授权测试应用访问同一受控站点实际命中不同规则；TCP/UDP，未知/共享/隔离 UID、签名变动、卸载、权限撤销、进程解析 off、GLOBAL、重载/离线清理负例。无 verified owner 不生效，不能退化为模糊包名。 |
| 网站/应用指定国家、节点 | RegionRouteTarget 与 RustRegionPrivateContract 未生产接通；固定叶子与 flat selector 有候选。 | 先固定节点和明确组，再原生同地区目标、稳定身份、实际故障切换、回读；仅批准成员、不跨地区；无候选明确反馈，不把公共 selector/history 假装私有 failover。 |
| Go 旧配置升级 / 覆写恢复 | RustModeOverrideStore 仅 mode-only，旧多字段会拒启动且菜单隐藏。 | 原文件保留、不静默删除/忽略安全字段；准确诊断，可恢复路径；支持项逐个读入、应用、回读；不同引擎/订阅隔离。 |

## P1/P2：逐菜单最小行为

| 页面 | 逐操作验收与当前缺口 |
| --- | --- |
| 订阅管理 | URL、文件、二维码、分享链接、名称/周期编辑、克隆/删除、激活、全部同步、详情/导出、失败保留。GET 元数据真缺失可使用既有 HEAD 兼容，存在但冲突不覆盖。每种协议和格式逐个验收，Rust 外部转换/VLESS URI 等仍有缺口。 |
| Provider / 高级覆写 | Rust 控制接口存在但导入拒非空 provider；先静态/内联，再同源有界动态缓存/刷新，实际成员读回；DNS/GeoSite/sniffer 与覆写按能力实现，不仅恢复菜单。 |
| 节点分享 | Go 多协议静态叶；Rust 仅严格本地 HY2/AnyTLS，URL 源、VLESS 尚缺。先 URL 静态叶绑定原始配置和 live leaf hash，一次性票据/确认，无损跨引擎回环；高级参数独立验证。 |
| 首页流量排行 | 今日/本月/上月、应用/网站/节点及实时连接。无历史隐藏，真实历史断线保留。节点数据已有但入口缺失；恢复 UI 不增加采样。短连接漏采、重复、跨午夜及清除不影响余额；Wi-Fi/移动归属不能猜。 |
| 活跃连接 | 同 owner/generation 的实际连接、规则、真实链、计数与未知 UID；空响应须 coverage receipt，不把解析失败当真零。 |
| 首页出口 IP/IPv6 | 真实 VPN 路径；规则模式下 IP 代表检测请求真实出口而非必然选中节点。无弹框、无结果隐藏、切源退役旧值。 |
| 网络设置 | VPN 应用范围/IPv6/私网/允许绕过有接入；Rust DNS 劫持固定、stack 固定、无系统 HTTP 代理、MTU 差异。逐项 Android Builder+原生配置+TCP/UDP/DNS 实测后开放，不能悄悄覆盖不支持值。 |
| 日志 | Go native capture/clear；Rust 应用诊断有、native stream/clear 未接。可清除存储的实际结果与未支持能力分开；脱敏导出/取消/全部清空，不加入凭据。 |
| 账户 | 共用 V2Board WebView/native 登录/会话/账户绑定同步；登录成功与导入成功分别展示、旧绑定与原订阅保留，真实套餐/余额才显示。 |
| 系统启动与工具 | 开机默认开启、用户关闭、上次 Ready/权限/解锁/有效配置；真实设备重启。快捷开关、外部入口走授权路径。Rust DNS cache native GET /dns/results 是实时有界读取，不是历史；Go 未证实等价。NAT/网络维度待实现。 |
| 设置/关于 | 主题语言图标、通知、版本更新，Go 自动更新与 Rust 包分开。320/360/393/412dp、1/1.3/1.5字体、浅深色、横竖屏、异常与回退。 |

## 证据要求

已有签名 ARM64 两包、真实订阅主机 JNI 加载、启动及模拟描述符接管；不是手机 VPN 端到端连通。现有 18 项 Go 管线差距、11 项整体验收分别销账。每个条目记录页面/操作、源码与原生 pin、APK SHA、合成 fixture digest、预期、观察值、测试层和状态。parser、mock、主机 JNI、CI APK 不能替代实际 Android 系统授权后的有界正反本地数据面请求。未经原生规则/目标和真实 owner 回读验收，分流生产开关保持关闭，按 capability 分阶段开启。未实测不宣称全功能已通过。
