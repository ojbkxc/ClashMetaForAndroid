# Sparkle 平台架构、分流体验与未来 AI 控制面设计评审

> 类型：源码调研、架构提案（非已实现功能说明、非发布通知）。  
> 参考项目：[xishang0128/sparkle](https://github.com/xishang0128/sparkle)，固定审查 `1e273800347bc69c22791ac04fe4001f7de91d67`。  
> 本项目：[ojbkxc/ClashMetaForAndroid](https://github.com/ojbkxc/ClashMetaForAndroid)；本次对照 Android 本地集成快照 `06b5c841d2fc6202f4ecc828c89fcf1c1ef9a834`，不是对线上 APK 或更新状态的断言。 
>
> 仅静态读取源码。未运行 Sparkle、桌面服务或上游脚本，未做真实节点、真机、跨平台实测；以下“已有”指可见源码路径，而非承诺全部功能已通过运行验收。Sparkle 仓库采用 GPLv3（见 LICENSE）；仅学习公开行为、交互与设计原则，不复制 Sparkle 源码、界面资产或受保护实现，不引入其 JS/Electron/服务依赖。第三方组件及未来分发的许可需分别核对。

## 1. 结论与产品边界

我们应发展成两条可独立维护的产品路线：

- **Go Android（Mihomo）**：继续维护现有成熟 Android 功能及用户迁移，不把它降级为旧版。保留六路测速、订阅导入/更新、规则/全局、原有分流优先级、账户与签名。
- **Rust Android**：共享 Android UI、用户可理解的控制面与中性领域模型，数据面由真实 Rust 引擎负责。静态订阅、协议、控制器、DNS、TUN、owner 等能力逐项验证；仍不支持的能力由运行时 capability 标记为不可用，不假用 Go 代理、不静默切引擎。
- **未来 Rust 桌面（Windows/macOS，Linux 可选其后）**：共享 Rust 领域模型和可独立测试的控制服务，平台适配独立。先保证能在单机安全启停、加载配置、查询组/规则/连接并恢复系统状态，再做桌面 UI 与高级管理；不要把 Android 工程、Android JNI 或 Mihomo 的内部模型当成跨平台接口。

双 Android APK 保持既有 `com.lxseek.alpha`、ARM64、签名和独立引擎识别；同包名两个 APK 不是可同时安装的两个应用，更新器不得跨引擎误升级。Windows/macOS 不沿用 Android 包标识、安装器、签名或应用更新逻辑。此提案不改现有版本号、不发布新版本。

Sparkle 的核心价值在于把配置管理、代理控制、状态观察、平台系统接管分离。它没有本项目完整的内置服务库与每应用指定节点工作流；其桌面系统代理、PAC、进程规则、DHCP 网关和内核规则是不同层级，不能将其平移为 Android 功能。

## 2. 实际控制链与源文件依据

以下路径均相对参考项目根目录。完整固定版本链接指向同一快照，而非动态 master。表中的 API 为 Sparkle 客户端可见调用；外部服务端/内核实现、请求验证和对应权限不能仅由客户端推断。

| 层 | 源码入口 | 实际行为 | 对本项目的启发 |
| --- | --- | --- | --- |
| UI | `src/renderer/src/pages/{profiles,proxies,rules,connections,dns,tun,syspeoxy,gateway}.tsx`，`components/sider` | 页面及功能导航，表单、筛选、虚拟列表、状态切换 | 共享状态模型和可复用控件，不复制桌面布局 |
| Renderer 数据桥 | `src/renderer/src/utils/ipc.ts`；`hooks/use-rules.tsx`、`use-groups.tsx` | 命令 invoke；SWR 读取，core-started 等事件触发重新获取 | 显式请求与只读快照，有效期与服务代次一起传递 |
| Preload 和主进程 | `src/preload/index.ts`（contextBridge，electronAPI）；`src/main/utils/ipc.ts`（handle） | Electron IPC 暴露并注册具体处理器 | 新控制面坚持最小授权、类型化命令，不向 UI/AI 暴露通用进程/文件/网络 IPC |
| 控制器 | `src/main/core/mihomoApi.ts:getAxios/mihomoWs` | 直连本地 socket，或经服务 socket 的 `/core/controller` 签名代理；HTTP + WS | EngineAdapter，内部控制器不能直接暴露给公网 |
| 配置存储/运行生成 | `src/main/config/{profile,override,controledMihomo}.ts`；`src/main/core/factory.ts:generateProfile` | 保存订阅、覆写配置，合成运行文件 | 原始/草稿/最终运行配置分层，严格事务和只读差异 |
| 生命周期 | `src/main/core/manager.ts:startCore/restartCore/stopCore`；`profile-check.ts:checkProfile`；`service-core-runtime.ts` | 文件生成、部分路径执行内核配置检查、本地进程/服务启动，监听状态和重启 | 单 owner、ready 回执、取消、重连、退出、回滚，所有命令明确边界 |
| 特权服务客户端 | `src/main/service/{api,key,auth-store,manager,fallback}.ts` | 通过本地服务 API 管理进程/系统设置；调用方签名 | 权限服务独立于 UI，不要求 UI 本体以管理员身份长期运行 |
| 平台接管 | `src/main/sys/{sysproxy,autoRun,ssid,startup,interface}.ts`；`core/network.ts` | 系统代理、自动启动、网络设备、DNS 等平台行为 | 独立 PlatformAdapter，Android VpnService 不等价 OS 代理 |

### 2.1 内核、服务及资源分发的事实边界

`package.json` 显示本快照为 Electron/TypeScript 客户端，依赖独立的 `@uruhalushia/sparkle-native`；`scripts/prepare.ts` 从不同发布地址准备 Mihomo stable/alpha、sparkle-service、SubStore、Geo/MRS 资源等，支持 Windows x64/ARM64、macOS Intel/ARM64、Linux 多架构。这里是调用方与打包准备逻辑，不是已审查的 Mihomo 或 sparkle-service 数据面源代码。没有证据证明 Sparkle 已具备真正 Rust 双引擎。其二进制依赖/动态下载方式不应当直接迁入本项目；我们继续以固定 upstream commit、明确 SBOM/许可、校验哈希、按平台签名验证构建和更新。

`main/utils/dirs.ts` 负责可移植目录与平台 socket/pipe；`manager.ts:startCore` 形成启动 profile，传递核心路径、参数、环境、日志上限等给服务。后者虽可表现服务独立生命周期，但不代表外部服务实现、安全验证和系统权限已经被审计。未来控制面应把调用方与内核进程/特权服务的权限分明，并禁止 AI 指定可执行路径、任意环境变量和参数。

### 2.2 核心 API 行为分组

| 操作 | Sparkle 客户端可见 API | 建议的内部统一接口（提案） |
| --- | --- | --- |
| 运行状态 | `GET /version`、`GET /configs`，服务 start/stop/restart 与事件流 | `getStatus()`，区分请求已接受、实际就绪、失败、未知 |
| 模式 | `PATCH /configs` | `setMode(mode, expectedState)`；真核心回读后提交 |
| 代理组 | `GET /proxies`，`PUT/DELETE /proxies/{group}` | `listGroups(page)`、`selectTarget(groupRef,targetRef,expectedState)`，支持解除固定能力需单验 |
| 测速 | `GET /proxies/{name}/delay`、`GET /group/{group}/delay`、provider healthcheck | 继续复用本项目六路测速，端点、测试类型和失败阶段明确 |
| 规则 | `GET /rules`，`PATCH /rules/disable` | 先实现 `listEffectiveRules(page)`；运行禁用非必做 |
| Provider | `GET /providers/proxies`、`GET /providers/rules`；按名称 PUT 更新 | `listProviders(page)`，用户主动 `refreshProvider` |
| 连接 | `GET /connections`、WS `/connections?interval=...`；DELETE 单连接/全部 | `listConnections(page)`、`getConnection(id)`；精准断开需确认及代次 |
| 遥测 | WS `/traffic`、`/memory`、`/logs` | 前台、低频、有界、按能力返回，不默认后台新增采集 |
| 桌面特权服务 | `POST /core/start`、`/core/stop`、`/core/restart` | Android 仍走既有 Service/Binder；桌面本地服务单独实现 |

`mihomoApi.ts` 直连及服务 API 超时配置为 15 秒；WS 有有限次数重连及清理。我们不要把高频 WebSocket 原样复制到手机：优先已有 Binder/本地桥接的低成本快照，使用请求期限、single-flight、generation、分页、取消/背压，页面离开即停。核心控制服务不是日常自动运行的 AI 代理。

## 3. 功能逐项评审

| 功能 | Sparkle 的实际实现与限制 | Android 两版迁移裁定 |
| --- | --- | --- |
| 订阅列表、详情、同步 | `pages/profiles.tsx`、`components/profiles/edit-info-modal.tsx`、`config/profile.ts`：remote/local、URL、名称、证书指纹、UA、更新周期、使用代理、覆写列表；读取订阅流量与网页/更新周期响应头 | 已有订阅管理继续精修；有必要借鉴详情分层、更新时间、实际配置来源；不使用域名冒充套餐、不默认泄露 URL |
| 自动更新/事务 | `core/profileUpdater.ts` 每 ID 维护 task/runningTasks，结束时安排下轮，失败下周期再试；`writeProfileContent` 先写原文件再重启；verify 默认 false，打开也仅 YAML parse；`restartCore`捕异常提示不保证抛回调用者 | 借鉴单飞/重试调度；不复制活文件覆盖或假回滚；坚持已验证 staged→validate→commit 与保留最后有效订阅 |
| 订阅转换 | `config/profile.ts` 的 SubStore 选项转给本地 SubStore，非普通下载自动全格式转换；`subStoreApi.ts` 单独接口 | 保留本项目现有兼容/转换路径与精确错误；不引入整个 SubStore、随意执行第三方脚本或假称格式完整支持 |
| 规则列表 | `pages/rules.tsx` 搜索 payload/type/proxy，Virtuoso；`rule-item.tsx` 展示 payload、类型、目标、临时禁用和有数据时的命中率 | **首选新增**「运行规则」只读，保留原顺序、来源、条件、实际目标；不替代网站/应用分流管理 |
| 规则禁用 | `mihomoRulesDisable` 请求用 core 规则 index，失败回滚 UI；未见持久化、稳定身份、强读回或 CRUD | 暂不开放已有订阅任意规则禁用；后续需真实能力、作用域、顺序、预览、用户确认与恢复；旧索引不可写 |
| 网站及应用分流 | `connection-detail-modal.tsx` 把主机/进程/UID/IP 等转换为规则片段并复制剪贴板，并非选择节点、保存或应用规则 | 本项目已有网站和应用管理及节点选择器；新增「此连接→创建规则」时复用已有事务、真实 Android app 身份、精确域名及用户确认 |
| 规则命中与统计 | core `GET /rules` extra 中 disabled、hitCount/missCount、hitAt/missAt；`rule-detail-tooltip` 显示百分比。连接详情另有 `rule/rulePayload/chains` | 仅展示引擎真实读回；hit/(hit+miss) 是该 core 定义的统计，不是成功率或流量占比。缺指标为未知；配置已加载不等于命中 |
| 代理组/Provider | `mihomoGroups` 并取 runtime group + proxies，按真实成员解析；少量缺失按 provider 定向获取，否则查询全集（阈值 8）；hidden 不显示；global 优先显示 GLOBAL，direct 返回空组 | 借鉴成员来源、懒加载、分组搜索和实选状态；保留地区筛选、两/三列及六路测速，禁止根据名称推断线路身份或代理成功 |
| 节点/规则资源 | `components/resources/{rule-provider,proxy-provider,viewer}.tsx` 使用 API 刷新；`getFilePreviewStr` 对 MRS 文本转换；存在路径读取与提权写入 | 可加只读 provider 状态、主动刷新与容量限制；不开放任意路径或提权编辑，Rust 未验证 MRS 不加载 |
| 活跃/关闭连接 | `pages/connections.tsx` 有活跃及近期消失列表、筛选、速度；1 秒缺失宽限，最近约 200 条内存缓存，部分路径不固定截断；`connection-groups.ts`按 process/IP 聚合 | 已有活跃连接排行（非全时段累计）不重做。新增详情、实际代理链、真实命中；消失只称最后观察，不作精确闭合或永久历史。速度按真实采样间隔而非固定 interval |
| 单连接断开 | `mihomoCloseConnection` DELETE /connections/{id}；代理选择可按链查连接并逐个断开 | 后续明确用户操作，按代次、连接 ID 精确选择。默认不同时关闭全部连接，避免无关应用中断 |
| DNS | `pages/dns.tsx`草稿/保存，`advanced-dns-setting.tsx`列表、fake-ip、hosts、resolvers、nameserver policy、respect-rules；保存 via controlled config 再 restart | 普通/高级分层、明确接管状态、本地校验和差异；分别验证两引擎支持的字段，不能把桌面 fake-ip/hosts/任意策略移植成可用按钮 |
| 代理模式 | `outbound-mode-switcher.tsx` rule/global/direct，先持久化后 PATCH，默认关闭连接并刷新组；不保证持久化与 live 请求原子 | 保留规则/全局与圆圈连接/断开；全局情况下本地补充规则明确不生效，Android VPN 覆盖范围仍可独立管理 |
| 日志/监测 | `mihomoApi.ts` WS；平台/服务日志各有事件流 | 保留现有导出/清空，不增默认遥测、长久连接历史或秘密输出，错误分类与真实状态分开 |
| 网关/系统代理 | `pages/gateway.tsx` Lantern 支持性/状态、LAN 设备与 DHCP；`sys/sysproxy.ts` OS 代理 | 桌面可单独规划，非 Android 普通 VPN 基础功能，不移植 DHCP、路由器或其他设备接管 |

### 3.1 分流优先级：不把配置覆盖误称实际命中

Sparkle `core/factory.ts` 先读原始配置，再按全局覆写顺序、当前订阅覆写顺序去重合成；随后合并 controlled 配置（DNS/嗅探可选接管），最终写运行文件。`utils/merge.ts` 支持覆写数组前置、追加及替换，对象键特殊合并；运行规则是否命中由核心决定。覆写脚本 `runOverrideScript` 通过 Node vm 执行，向脚本提供 fetch、Buffer 等；未见严格资源限额/超时，因此不移植此类任意脚本机制。

本项目保持现有已定义的排序与事务，不能因新增 UI 而颠倒订阅优先：

1. 平台 VPN/TUN 覆盖先决定流量是否进入该应用 VPN；未进入不能被本地规则处理，也不能被伪称已经直连规则命中。
2. 代理模式决定处理语义：全局不适用本地补充分流；规则模式才按引擎实际顺序匹配。
3. 保留订阅原先明细规则优先及末尾 fallback，已支持的本地网站/应用规则按现有引擎的有序插入逻辑；不应通过隐藏/禁用订阅规则偷换优先级。
4. 解释规则的来源、匹配类型、目标组及实际代理链不同字段。一次请求的观察不能证明服务的长期地区适用性。
5. 只有引擎提供真实匹配读取才显示命中；若不能提供，展示已保存/待载入/已载入（不等于命中）/不支持/需重选/失败。
6. 每订阅独立配置；同一订阅刷新稳定，真实节点身份变化需要重新确认，不能因随机字段变化清空，也不能把名称相同当成相同节点。
7. 识别应用应基于平台可验证身份，而不是 UI 标签、包名字符串猜测、共享 UID 或桌面 process 名称。Android 的同 UID 多个包且身份不可区分时应显示未知，不允许错误建立规则。

对照本地 Android：`service/src/main/java/com/github/kr328/clash/service/ClashManager.kt` 已有 `queryActiveTrafficRanking` 的 single-flight、readyGeneration 前后确认、真实 singleton UID 身份；`LocalPurposeActivity.kt`、`LocalAppRouteReadback.kt` 与 `service/route/LocalPurposeRoutes.kt`、`LocalAppRoutes.kt` 已有本地规则编辑及 scoped 状态核验；`core/src/main/golang/native/config/purpose_routes_test.go` 已检查订阅规则身份/顺序及优先性。新功能优先扩展这些边界，而非重复建分流表/排行榜。

### 3.2 UI 建议

- 代理页继续采用高亮的规则模式「分流」入口。分流管理保留「网站｜应用」和已有「已设置／常用／全部」筛选、真实品牌/系统图标、同一节点选择器。新增「运行规则」入口归于管理页或高级菜单，不把几十上百条规则塞进节点卡。
- 「运行规则」用轻量列表：顺序号、条件、目标、来源标签与真实状态；支持搜索域名/类型/组名；详细解释来源和优先次序，规则无效使用真实原因。
- 「连接」用当前活跃连接为主，可按应用、网站、节点分类，展示目标/实际代理链/规则/时长/上传下载；全量技术字段仅展开详情；没有可用的数据就显示未知。只需 2–5 秒可见时采样和稳定排序，分页。保留首页现有流量排行，勿因移动端菜单切换触发额外后台轮询。
- 「从连接创建规则」预填精确主机或真实安装应用身份，用户选择节点后确认；不自动从单次连接扩大到整个公共后缀、DNS 嗅探未知来源或向其他应用传播。采用已有 CAS、保存、读回、恢复默认。
- 订阅详情增加只读配置来源/变化预览（当前订阅原始、已验证转换、局部覆写、实际加载摘要），默认隐藏凭据；完整敏感配置只能专门用户授权的本地查看入口。不要在普通错误提示展示 Token/private key。
- 保持 ChatGPT 风格白/浅灰和炭黑/深灰，16–20dp 边距/圆角、48dp触控、深浅主题、小屏/大字体。高级功能逐步展开、不增加首页冗余按钮；图标采用已授权本地资产。

## 4. 平台适配：不要把 OS 代理当成核心分流

| 平台 | Sparkle 源码可确认的行为 | 我们未来的实现方向（提案） |
| --- | --- | --- |
| Windows | `sys/sysproxy.ts` 支持注册表选项、系统代理/PAC、本地特权服务或 CLI；`core/manager.ts` 使用 `-ext-ctl-pipe`；`sys/autoRun.ts` 使用计划任务登录触发、最高可用权限 | 独立 Windows adapter；用户显式选择系统代理或 TUN，接管前读原状态，撤销时 CAS 恢复；受限用户+必要特权 helper、命名管道 ACL，先验证签名驱动及退出后资源复原，不默认长期管理员 |
| macOS | `core/network.ts` 查默认设备及服务、networksetup 管理并恢复 DNS，仅 darwin；`sys/sysproxy.ts` PAC/系统代理、onlyActiveDevice；`autoRun.ts` 登录项；manager 使用 Unix socket | 先验证用户级代理及平台签名/公证，TUN/NetworkExtension 或其可行适配需独立评估授权与分发；按网络服务跟踪修改与恢复，不改用户已有 DNS，绝不要求关闭系统保护 |
| Linux | 系统代理 bypass 平台默认值；`autoRun.ts` XDG autostart desktop 文件；manager Unix socket；`core/permission.ts`平台权限分支 | 作为可选后续，TUN/路由/DNS与发行版、桌面环境、权限模型分开验证；仅修改本应用拥有的状态，无全局任意 root 命令 |
| Android | Sparkle Electron 桌面应用无 Android VpnService 适配；进程名/路径、桌面接口、PAC 不能证明 app 数据进入 VPN | 现有 Android VpnService、用户授权、前台 service、TUN FD 及保护 socket、网络生命周期、包/UID身份；系统 VPN 范围是独立高级项，真正节点选择只对进入 VPN 且匹配规则的连接有效 |

PAC 或手动 OS 代理只能影响遵守该代理设定的客户端，绕过列表用于 OS 是否把请求交给代理，不能解释为内核规则的 DIRECT、目标节点或整个设备保护。桌面 TUN、系统代理、核心模式应分别显示状态；手机不添加无意义的 OS 代理键。LAN 网关/DHCP 影响其他设备，排除首版范围。

需要保护用户手动更改的 OS 网络状态：用 scoped lease/owner token 和接管时快照，恢复仅在当前值仍为本应用设值、设备与账号相符时执行。异常退出时可恢复本应用资源；不能覆盖别人新改的代理/DNS，也不能自动删其他应用的服务、路由或配置。实际权限失败必须反馈而非尝试无边界提权。参考项目 `core/permission.ts` 中 macOS/Linux 存在将核心调整为 root owner + setuid 的历史授权路径，Windows 使用 elevation task；本提案不复用长驻 setuid 核心、任意管理员命令或长期提权方式。

## 5. 最小模块与数据契约（独立设计）

建议先扩展当前 Android 的 `IClashManager`，以类型化接口保持既有兼容。未来 Rust 控制面可逐步抽离为纯 Rust library，平台 I/O 单独适配。不是立即多新建进程、框架或一个共享数据库。

```text
应用 UI / 将来经授权的 AI 工具
        ↓  typed commands & sanitized snapshots
Application / Policy Orchestrator
        ├─ Domain Models + Capabilities + CAS / Transaction / Receipt
        ├─ Profile Repository & Validation (last good + staging)
        ├─ Engine Adapter : Go / Rust
        ├─ Platform Adapter : Android / Windows / macOS / Linux
        └─ Auth + Secret Store + Redacted Audit (bounded)
```

| 模块 | 职责 | 当前/推荐实现边界 |
| --- | --- | --- |
| Domain | 中性配置 ID、节点组身份、规则、连接与错误 | 可序列化，不含 Android Context、路径、任意 URL 或 core JSON 原对象 |
| EngineAdapter | 生命周期、配置校验/加载、mode/选择回读、规则/连接快照、capabilities | Go 与 Rust 分别实现；不支持显式 unavailable，不写死并非真实的数据 |
| ProfileRepository | 每订阅隔离的配置、来源、修订及事务；最后有效版本 | 复用现有 profile 候选事务，不直接写替换正在使用的资源 |
| PolicyCoordinator | 复用网站/应用策略的读写和恢复，合成已授权的局部 overlay | 不改变现有订阅相对优先级；读取/写入 scoped CAS |
| PlatformAdapter | VPN/TUN/system proxy 授权、owner、设备状态、恢复 | 完全平台特定，不能用桌面进程假冒手机 app |
| Query/Presentation | 分页、过滤、稳定排序、短生命周期的只读状态 | Android Binder 设置字段/页面/总内存限制，小屏只请求当页 |
| Security broker | 授权、调用身份、范围、短期能力、去敏、审计 | 默认本地；后续条件具备时才做远程/AI 接入 |

### 5.1 统一标识与回执

以下为接口设计示例，并非源代码或已实现 schema。

- `SnapshotToken(engine, profileId, configRevision, generation)`：每次核心有效装载重新确立 generation；profile、engine、运行代次应同时验证。网络、模式、home 路由等易变读回按需加 stateVersion/networkEpoch，避免旧观察冒充当前结果。
- `Capabilities` 分别描述 platform/engine 当前实际支持：ruleSummary、ruleHitStats、connectionDetail、appIdentity、providerView、providerRefresh、localWebsiteRuleWrite、localAppRuleWrite、mode、DNS 特性等。由 adapter 与运行状态协商得出，不靠设备/引擎名称猜测。
- `EffectiveRuleSummary`：opaque id、ordinal、source（subscription/localWebsite/localApp/final/unknown）、matcher 及条件公示范围、target、可选 hit stats 与观察时间。仅在实际运行顺序/来源被证实时填充；缺来源或匹配字段则 unknown。
- `ConnectionSummary`：连接 id、观察时间、verifiedOwner?、host?、match?、actualChain?、up/down counters。只有真实、当前 scope 的记录才归到对应 app/website；无真实归属就未知。
- `MutationRequest`：operationId/idempotencyKey、expected token、明确后的 typed payload 与 action scope、审批回执。禁止任意 shell/YAML merge/raw controller URL/绝对路径。
- `MutationReceipt`：已接受/未执行/等待应用/已读回验证/冲突/部分失败/失败/未知，返回新 scope、可恢复的安全操作引用。读取失败不能当成变更未发生，更不能盲目重试。

分页 cursor 必须绑定 snapshot token；重载或失效返回 stale 并重新查询，不使用列表序号作为操作 ID。可先设计每页 50–100、字段最大长度及响应字节上限，最终通过 Android Binder 和大量节点/规则真实压力测试确定。前台可见时合并同类请求，取消不必要的采样，避免无限历史缓存；不在后台保留长期连接域名/IP/应用使用记录。

## 6. 未来 AI 控制能力：先预留契约，不后台运行 AI

目标是未来让用户说“显示某项功能的状态”“把已确认的服务设置改为某个现有目标”“恢复刚才改变的设置”时，AI 能用明确、有限权限的 typed tools 经过同一业务事务完成操作。AI 不是核心，不直接管理 TUN、socket 或私钥；即使 AI 不接入，控制面也能服务 UI 和自动化测试。

### 6.1 动作链：Read → Plan → Approve → Apply → Verify → Undo

| 阶段 | 合约与用户体验 |
| --- | --- |
| Read | `get_status`、`list_profiles`（无凭据）、`list_groups`、`list_rules`、`explain_connection`（可选且经隐私授权）、`get_capabilities`；只读不发送额外探测请求，不启停核心 |
| Plan | `plan_change` 只生成变更草案。列出目标、影响范围、当前值→拟改值、引擎/模式支持、是否会中断连接、风险、预计重载/复原；不实施、不写活配置 |
| Approve | 需要变更操作时由用户对具体计划确认；授权绑定 action + exact scope + 状态修订 + 过期时间，不以 AI 输出、网页、订阅内容或过去无关授权代替 |
| Apply | `apply_plan(planId, expectedToken, approval, idempotencyKey)`；服务校验身份、能力、审批、CAS、配额；失败保留最后有效配置。不得把超时误认为未执行 |
| Verify | `verify_receipt(operationId)` 读取核心/服务真实状态并核对，区分保存、载入、执行与实际连接；只读核验不隐式添加主动网络探测 |
| Undo | `plan_undo`、用户确认后 `apply_undo`，只恢复本次操作拥有的变更，并检查当前状态是否被其他用户或进程修改；过期/冲突提示，不反复覆盖 |

本地可信 UI 的现有明确点击动作可作为该 UI 当前操作的意图凭据；来自未来 AI 的计划不能绕过 UI 用户确认或权限。单连接终止、代理停用、全部规则恢复、订阅切换等影响连接/既有设置的操作明确标明影响。没有实际能力的动作返回 unsupported；不得让 AI 猜测指令、向外部工具转发秘密或自动更改协议。

### 6.2 类型化权限与秘密隔离

建议权限按能力显式枚举，而不是通用 administrator 权限：`status.read`、`profiles.summary.read`、`groups.read`、`rules.read`、`connections.summary.read`（隐私敏感，单独授权）、`route.plan`、`route.apply.confirmed`、`mode.apply.confirmed`、`connection.close.confirmed`、`rollback.confirmed`；按 device、engine、profile、user、操作与时限约束。默认 read-only 最小范围，编辑默认未授权；禁止新增任意远程脚本执行、任意文件访问、任意请求转发、私钥导出、宽泛权限提升、绕过认证/后台偷偷改配置。

- 订阅 Token、URL 参数、代理认证、Private/Public Key 关联、账号信息、服务密钥、完整配置、连接域名细目默认不输入 AI。审计、日志、异常、计划、工具返回及截图统一脱敏字段模板；连接具体 host/app 由用户明确打开本地详情，禁止未经许可发送给远程模型。
- AI/远程输入、订阅内容和日志都是不可信数据，不当作工具指令。控制命令只解析 schema 允许字段，拒绝 unknown、超长、恶意嵌套，不把文本传给 shell、路径或裸 HTTP。
- 秘密由平台 secure store 独立管理，UI/AI 获得 opaque handle 及必要摘要。不得将现有分享/复制能力隐式授权给 AI；需要分享凭据时沿用真实用户授权入口。
- 审计仅记录 actor、action、scope 的非秘密标识、时间、授权引用和状态/原因码，有限保留、用户可清理。不写入完整请求/配置/私密连接史。
- 实际核心或服务不可用时，返回明确错误与未验证状态；AI 不自行重复执行或提权“修复”。

### 6.3 本地和可能的远程入口

Sparkle `service/api.ts` 可见签名 canonical request 由版本、timestamp、nonce、keyId、HTTP method、path、规范 query、正文 Hash 组成，`service/key.ts`签名；本地 socket/管道传输由签名服务 API 管理。参考其“拆权”理念，而不是复制协议或宣称外部服务验证已经完整。Sparkle `service/auth-store.ts`实际写 storage=plain 的 envelope（temp file、0600），不应把这种做法误称安全硬件密钥存储；我们优先 Android Keystore、Windows 系统安全存储、macOS Keychain、Linux 可用安全存储。

**本轮只预留接口文档，不新增监听器、MCP server、端口、API key、AI SDK、常驻进程或轮询。** 真接入时优先在同设备、本应用可信 UI/本地进程中，Android private Binder 校验 caller 与权限，桌面本地管道或 Unix domain socket 限制 ACL/peer identity；与特权 helper 分离。禁止把控制器直接开放 LAN/公网、默认自动配对或将未认证的本地 loopback 当作已授权。

未来远程确需支持时另议：默认关闭，用户明确配对到命名设备和有限 read scope，使用加密认证通道、客户端认证、短期可撤销授权、服务端重放保护、速率限制、完善审计/吊销。变更计划由用户明确确认，客户端身份和批准范围必须重新校验；远程调用不可上传私密流量史、导出凭据或者自动获得特权。配对、授权、远程解除/超时和失败需独立测试；不得通过远程控制规避 Android/桌面系统权限。

## 7. 分阶段实施与验收

建议每阶段合并前先校准最新 main，按实际任务可拆六路并行、独立 patch、共同回归；保持原用户配置并分别报告源码提交、构建/测试、真机验证、发布。以下为计划，不代表已完成。

| 阶段 | 交付件与边界 | 验收门槛 |
| --- | --- | --- |
| P0：统一只读控制面 | 补 capability/运行代次、运行规则列表与真实连接详情，保留现有流量排行/分流 CRUD | Go、Rust 每项独立确认真实快照；未支持呈现未知；profile/reload/mode/断开后拒旧回执；无新权限/后台采集；IPC 字节和页上限通过 |
| P1：细节交互与事务 | 从已观察连接进入现有网站/应用规则编辑，来源/顺序/选择可解释，配置差异/Provider 只读；安全的主动更新 | 订阅原规则优先、应用身份和域名验证、确认/读回、快速点击/取消/失败/回滚；旧数据兼容，Rust unsupported 不允许写入或启用伪功能 |
| P2：Rust 桌面最小闭环 | 从纯 Rust 领域模型切出 adapter、持久化、状态/命令权限；Windows/macOS 单平台先可验证地启停与恢复、导入/加载、组与规则读取 | 各平台实际权限/签名评估、正常与异常退出、手动改 OS 设定后的 CAS 恢复、睡眠/换网、多用户/权限失败；不发布未通过平台 |
| P3：高级设置/扩展 | 按 verified capability 的 DNS、TUN 高级、Provider、桌面特定代理；Linux 另排；预留 AI schema 文档 | 明确哪些只是 UI、哪些为已验证引擎和 OS 能力；真实设备端口/路径/授权测试，不默认添加平台接管 |
| P4：AI 控制试点 | 本地只读状态/计划、有限已确认操作、verify/undo；远程如需另行评审 | 恶意输入、越权、stale token、重复请求、过期及撤销、变更失败与不确定结果、秘密脱敏和禁后台负载测试；设备主动同意 |

### 7.1 共同测试矩阵

- 规则：原有顺序与原对象不变；精确域名与后缀；同域名多应用；配置含重名组/同名节点却实质不同；原有拒绝/直连与补充规则关系；全局/规则状态；provider 变动、配置冷/热加载及异常。
- 应用：同 UID 多包未知、卸载/重装/签名更换、已保存但应用不存在允许安全恢复、权限拒绝、独立 VPN 范围、不能通过 DNS 结果推断调用者。
- 连接/统计：真实链路、空/缺字段/未知、计数倒退/溢出、采样误差、同一连接多跳不重复记账，消失/断开/停止显示及时间窗已说明；严禁网站可访问性、出口稳定性或连接成功的伪造。
- 并发/持久化：相同订阅连续更新十次、真实节点凭据变化、不同订阅隔离、取消的回执不能覆盖新代次、进程强杀、保存/重启失败、离线恢复、从原版到新版升级；保留最后有效版本。
- 性能：20、500、4096 个节点/规则和大量连接；分页/字节/内存上限；一次采样单飞、稳定排序、非主线程解析、底部面板/首页切换不触发重复高频采样；绑定 Android 生命周期，主动离开即停止。
- Android UI：320/360/393/412dp，字体 1.0/1.3/1.5，深浅色，两/三列，未知、加载、失败、空状态；分流入口仅规则模式；无真机必须标注「模拟/静态」，不能用示意图替代实际设备截图。
- Go 与 Rust Android：现有协议/转换回归、ARM64 Release、签名/包名、R8 serializer、更新身份、真实服务/TUN/规则验收；Go 版本不能因为新功能丢失，Rust 能力要逐项真实实测。
- 桌面：分别测试 Windows/macOS 的用户环境、批准/拒绝系统代理与 TUN、系统状态恢复、多个网络接口、睡眠唤醒、应用崩溃与重复启动。Linux 需要独立测试。只要缺实际平台环境则标记未验证。
- AI：空/恶意/超长字段、权限逃逸、跨用户/设备/订阅引用、指令注入、过期计划、重放/重复、取消、用户在计划和执行之间手动变更、公有日志和外部模型泄密；撤销权限后所有相关调用失败。

## 8. 固定源码索引

建议用以下链接定位参考。全部为审查快照，文档本身不包含上游源码块；源码实现细节由该固定 commit 核对。

- [资源准备/外部依赖](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/scripts/prepare.ts) · [路径/socket](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/utils/dirs.ts) · [构建包说明](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/package.json)
- [许可证](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/LICENSE)
- [主进程 IPC](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/utils/ipc.ts) · [Preload](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/preload/index.ts) · [Renderer IPC](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/utils/ipc.ts)
- [Mihomo API](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/mihomoApi.ts) · [控制服务 API](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/service/api.ts) · [服务密钥存储](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/service/auth-store.ts)
- [订阅模块](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/config/profile.ts) · [更新任务](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/profileUpdater.ts) · [配置合成](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/factory.ts) · [合并](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/utils/merge.ts)
- [规则页](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/pages/rules.tsx) · [规则开关及统计](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/components/rules/rule-item.tsx) · [Controller 类型](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/shared/types/controller.d.ts)
- [连接详情](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/components/connections/connection-detail-modal.tsx) · [连接分组](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/components/connections/connection-groups.ts) · [连接页](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/pages/connections.tsx)
- [DNS 页](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/pages/dns.tsx) · [配置接管](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/config/controledMihomo.ts) · [模式切换](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/renderer/src/components/sider/outbound-mode-switcher.tsx)
- [核心生命周期](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/manager.ts) · [配置检查](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/profile-check.ts) · [服务运行状态](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/service-core-runtime.ts)
- [系统代理](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/sys/sysproxy.ts) · [网络恢复](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/network.ts) · [开机启动](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/sys/autoRun.ts) · [权限](https://github.com/xishang0128/sparkle/blob/1e273800347bc69c22791ac04fe4001f7de91d67/src/main/core/permission.ts)

**本轮裁定：** 先把控制面、真实分流观察和现有两版 UI 契约设计好；未来 Rust 跨平台与 AI 接口均保持可选、分层、最小权限、真实验证。不为远期需求添加当前无用依赖或运行成本。
