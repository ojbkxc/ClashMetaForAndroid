# Rust 内核多平台边界（路线规划，不代表已发布）

## 范围与来源

- 工程落地总清单、实测体积账本与 AI 接手步骤见 [跨平台演进与接手蓝图](CROSS-PLATFORM-ARCHITECTURE-PLAN.md)。
- 老 Go/Mihomo 只维护 Android ARM64 APK，不延伸桌面或服务端，不改变现有配置及升级兼容性。
- 新 Rust/Meow 目标：Android、Windows、macOS、Linux 桌面、Linux 无桌面服务与 Web 管理。当前 Android Rust 已有签名手动预览（`v2.0.4`，已切换内置 `Country.mmdb` + `geosite.dat` 并补齐 `GEOIP`/`FINAL`/常规规则与分组兼容）；已通过隔离预发布渠道 [`desktop-v2.0.4`](https://github.com/ojbkxc/ClashMetaForAndroid/releases/tag/desktop-v2.0.4)（源 `18d6449`）提供 Linux/Windows/macOS 六目标（AMD64/ARM64）便携桌面预览包，内含 `lxseek-desktop(.exe)`（本地回环 HTTP 服务 + Win/macOS 系统托盘 + 原生 WebView 界面 + `--service` 无头模式，复用 `rust-profile-import` S1/S2 归一、支持 Windows HKCU 与 Linux GNOME/KDE 崩溃可恢复系统代理、Windows Job Object / Linux `PR_SET_PDEATHSIG` 孤儿清理、`--print-systemd-unit` 与每订阅节点选择持久化）、`lxseek(.exe)`、`lxseek-cli(.exe)`、离线 `Country.mmdb` + `geosite.dat`、Linux `lxseek-desktop.service`/`lxseek-desktop.desktop` 与 Windows 官方 `wintun.dll` 0.14.1（另附独立 `.exe` 核心），但仍无 MSI/DMG 安装器、无系统代码签名/公证、未完成桌面真机 GUI/DE/TUN/系统服务验收，不得称已正式发布或已完成真机验收。
- 无头管理安全边界（main 开发中）：启动只输出本机 URL 与运行时文件路径，不输出控制凭据或带凭据 URL。控制凭据由系统 CSPRNG 生成，失败停止启动；Unix 新写入的 `runtime.json` 从创建即采用 0600，原有运行实例交接不改写其文件。命令行管理从本机受保护文件读取凭据并以请求头提交，避免日志或命令参数记录。Windows ACL、浏览器历史中的旧查询参数鉴权和完整跨平台权限仍待验证；本次不扩大监听范围，不改变原有浏览器鉴权方式。
- 桌面出口 IP（main 开发中）：仅在实际运行的本机代理控制接口、分配的 mixed-port 和规则/全局模式均核实后，用户主动请求一次出口观测。固定 HTTPS 目的地，禁止重定向、直连回退及后台轮询；请求前后读回控制范围，拒绝陈旧响应和非公网地址。该结果仅是经本地代理的单次实际观测，规则模式下不等同于所有网站或某节点的永久出口。
- 3c21d2e4 基线：`core/src/rust/README.md`、`tools/{prepare,build}_meow_ffi.py` 从 meow-android e182554db37682b81204f56c4960fec6e677ef6e 提取 FFI，Cargo.lock 锁定 meow-rs v0.34.1#5ace53975cb654b8d26b7359bbe7390cb2c7ef61。
- 上游已分离 meow-common/config/dns/proxy/transport/tunnel/rules/api/app/cli。README 已介绍 Linux systemd、Windows SCM、macOS launchd，以及 `http://127.0.0.1:9090/ui` Web 管理、同用户受保护 secret 的 CLI。优先审核、复用已有入口，不复制 Android，也不假定本项目已经验证这些功能。

## 目标平台与交付边界

以下为产品路线，不是支持清单或发布时间承诺。旧 Go/Mihomo 只稳定维护 Android ARM64；以 Rust/Meow 为未来通用服务核心，控制 API 与管理页面共享，系统服务、网络适配、权限和必要的原生界面分别实现。

| 产品形态 | 64 位构建目标 | 阶段与专用验收 |
|---|---|---|
| Android 手机/平板 | arm64-v8a | 当前双 APK；分别通过签名、升级、TUN/权限、网络切换、IPv6/DNS、配置兼容与真机验收。 |
| Linux 无桌面服务 | amd64、arm64 分包 | 第二阶段优先：daemon + CLI + localhost Web，systemd 生命周期、非 root 最小权限、DNS/路由恢复、管理面安全。 |
| Linux 桌面 | amd64、arm64 分包 | 共用同一服务和管理 API，独立桌面入口、系统代理/网络授权、安装卸载。 |
| Windows | amd64、arm64 分包 | 独立验收 SCM、Wintun、驱动与签名、ACL、升级回滚。 |
| macOS | amd64、arm64 分包 | 独立系统版本、网络权限、NetworkExtension/utun 方案、签名公证及 launchd。 |
| Docker / NAS / OpenWrt | 64 位；具体架构按平台验证 | 基于已验证 Linux 服务，单独验证容器权限、设备/路由/DNS、发行版与系统包生态差异；不默认授予容器特权。 |
| Android TV | 64 位；具体 ABI 待验证 | Android 原生权限/启动、遥控器和大屏UI、设置与服务进程、安装渠道。 |
| iOS / iPadOS | 64 位；具体系统范围待验证 | 依赖相应网络扩展、平台授权、分发签名、沙盒资源限制及真实设备；不直接移植 Android JNI。 |
| HarmonyOS NEXT | 64 位；具体 ABI/系统版本待验证 | 原生网络、账户、后台服务与 UI 适配，核对平台授权及发行要求；不依赖 Android 兼容层假装支持。 |

不支持 32 位或过老的系统；具体最低版本须在逐平台适配后公布，不能仅凭 Rust 目标名称承诺系统兼容。Android 保持现有 `minSdk` 和 `arm64-v8a`，如明确需变更应独立说明升级影响。原生开机自启为默认开启、用户可关闭的产品设计目标；保留已有明确用户设置，恢复此前有效已运行状态，权限撤销/无配置/手工停止均按系统及用户意愿处理。Android 已有实现，桌面、容器及移动平台的服务生命周期分别验收，不能用常驻轮询模拟系统自启。

## 当前事实与验收差距

- Android ARM64 已有同源码 5a27987、v2.0.4/200049 的两份公开签名 APK：Go 正式包 26,155,555 B、纯 Rust 手动试用包 25,557,637 B（小 2.29%）；同包名、历史签名，两个包均经过实际公开下载、SHA/签名/ABI 验证，纯 Rust APK 无 Go 辅助库。旧 40 MiB 混合 APK 数字仅是历史实验；设备端完整协议、升级、配置迁移、流量性能仍待验收。旧 v2.0.3/200048 仍保留；见 [正式发布页](https://github.com/ojbkxc/ClashMetaForAndroid/releases/tag/v2.0.4) 与 [体积路线](RUST-APK-SIZE-ROADMAP.md)。
- Go 应用规则能力已进入仓库并通过最新编译修复后的 CI，实际应用归属和路由需真实设备验证；Rust 本地应用规则正在完成可信 UID/包名、原生规则匹配与完整生效回执，未接通生产的功能必须明确不可用，不复制 Go 状态或模拟成功。本地网站、应用策略仍需保留订阅既有优先级，失效按实际状态提示。
- V2Board 共享账号与订阅数据模型、订阅编辑/扫码、单节点链接/二维码是两版共用界面；既有功能按版本实际能力展示。凭据只用于授权来源，节点格式不能无损表示时拒绝分享，不从旧日志/历史配置推测参数。出口 IP 默认仅在 Android 首页前台已验证 VPN 中做有限检测，读取实际结果；活跃排行和用户授权的本地已观察历史分开；最新开发源码支持按当前订阅及内核独立的今日／本月／上月聚合，已实际双 APK 编译验包，但未正式发布或真机验证，不冒充计费记录或完整网络历史。内置 DNS 等高级工具单独验证，默认跟随订阅，不无故覆盖现有 DNS 策略。
- 一套通用 Rust service API/schema 与管理页面，仅为路线；Linux headless 作为下一阶段的第一宿主，已确认上游有 `/ui` 与 CLI 可供审核复用，固定版本上游已在 amd64/arm64 验证构建，但本项目未完成桌面、服务端和其它移动平台的实际编译、系统能力或授权验证。

## 共享层与平台边界

| 共享 Rust 层 | 平台宿主职责 |
|---|---|
| 固定版本引擎、订阅/配置数据模型、严格解析、策略选择读回、受控测速、DNS 与连接快照、无密钥版本信息和有界错误 | Android APK 的 VpnService/TUN fd、JNI、socket protect、UID/package、网络适配、开机接收器、设置/通知/权限/存储 |
| 生命周期协议：验证、原子加载、真实就绪回执；失败回滚、显式停止；各会话独立能力与配置 | Windows SCM/桌面启动、支持的 Wintun 与路由适配、IPC/ACL、签名和驱动许可；macOS utun/NetworkExtension 选型、entitlement、签名公证、launchd；Linux TUN、路由与 DNS 恢复、systemd/桌面集成、权限分离 |
| 有界、版本化、认证控制 API，跨平台 JSON schema/错误码、只读快照及显式能力探测，合成配置测试 | 不把 Android Java 类、Binder/PFD、Gradle/NDK 或 Android 专用补丁作为桌面依赖。UI 通过适配层展示同一能力；未支持的能力明确不可用，不调用旧 Go 或模拟结果 |

现有 Android 专用隔离点：`RustEngineRuntime.kt` 持有 VpnService callbacks/fd/本地鉴权；`MeowCore.kt` 保留 JNI ABI；`core/src/rust/` 提取、控制器、隐私、TUN 收据以及 NDK/jni exports 只作用于 Android 构建；`TunService.kt`、`ConfigurationModule.kt`、`TunModule.kt` 确认真实 Android 状态；`RustControl{,Http}.kt` 是 Android REST consumer，不是公共 Rust 库。后续抽取共享 API 合约及 fixtures，不要求桌面 JVM 或 Android SDK。跨平台保持安全修正语义，独立构建产物和 ABI。

## Linux headless 服务 / Web 管理

优先以原生 Rust meow-app/CLI 验证无需 Android SDK/JNI/GUI 的独立 daemon，审核已有 /ui 和 CLI。systemd 使用专用非 root 用户、独立凭据与配置目录权限 0700/0600，最小权限；不默认 root、不继承用户代理配置或环境秘密，不无条件覆盖系统 DNS、路由、防火墙；退出或崩溃恢复原状态，限制重启循环。CLI 提供受控 validate/status/start/stop/reload，结果真实。单二进制嵌入静态 Web 资源或独立静态包是后续评估选项，需验证许可证、大小、缓存、更新完整性。

Web 管理默认数值 loopback、本机访问、非空强随机独立凭据，绑定与鉴权成功后才就绪。静态 UI 与 API 同源优先；校验 Origin/Host、CORS、CSRF，拒绝无鉴权请求、查询参数 token、凭据日志及订阅中的 Dashboard/API 覆写。远程管理默认关闭；管理员明确开启后才配置 TLS、认证、最小权限、访问地址限制、会话撤销、限流、脱敏审计。不得默认公开无认证管理端口，不把远程配置当可执行脚本。默认不启用可执行模块/脚本或额外敏感控制功能，不借复用恢复 Android 已去除的功能。

Windows 上游构建会下载并内嵌 Wintun DLL 0.14.1，须固定来源并核验签名、校验和、许可；服务二进制应放管理员控制目录，ProgramData 日志/配置应收紧 ACL，不能原样照搬安装脚本。macOS 权限、签名、公证，以及 Linux 发行版和服务限制均需独立验证。

各平台的开机启动设置默认开启，保留用户已经明确关闭的选择；只恢复此前成功运行、未被用户手动停止且仍有有效配置与系统授权的服务，不绕过宿主平台授权或启动限制。Android 的双内核共用该设置；桌面和无桌面平台尚须实现并验证，不能提前宣称支持。

## 验收路线

1. 优先完成 Android 双 APK 的独立 native 构建、ABI、签名、配置兼容、六并发测速、真实 TUN、IPv4/IPv6、DNS、权限、网络切换、boot。IPv6 TUN 配置不等于出口 IPv6；DNS 传输族与返回 AAAA 不同；出口 IP 默认首页前台有界检测，区分地址族和实际请求路径，禁止失败回落直连、禁止敏感日志。明确真机未验收项。
2. Rust 公共 API/schema 合约测试：真实读回、鉴权、字段兼容、凭据/Unicode、超限/取消、状态机、失败回滚、恶意配置与断网；保持 Android 行为不变。
3. Linux headless 独立构建、CLI/服务测试（最小权限、端口冲突、崩溃、DNS/路由恢复、管理面安全）；同一 API 验证静态 Web 管理。必要时独立验证 opt-in 远程 TLS、鉴权及 CSRF。随后 Linux 桌面与 Windows/macOS，逐平台验证 x64/ARM64、权限/驱动与签名公证、安装卸载、升级回滚、性能/内存、电量；未实际验证不可宣称支持。
4. 每平台独立产物及发布审查，保留 Meow 两套 MIT 署名、依赖和第三方驱动许可，记录版本、来源、签名、校验和、真实测试报告。现有 Android arm64-v8a、包名及发布流程不变。不为了桌面路线提前加入未经测试的依赖。

## 资源预算与复用

- 只维护一套通用 Rust 核心和控制面；平台层仅实现系统网络、权限、服务管理和 UI 对接，避免并行运行同功能的多个核心。当前已公开的纯 Rust 手动预览 APK 不包含 Go 辅助库；Go/Mihomo APK 独立保留，Rust 兼容范围仍须逐项验收。不能为了减小包体破坏现有兼容性。
- 服务就绪和状态采用事件/有界快照；管理界面不可见或断开时停止界面轮询。默认不后台探测出口、不记录敏感历史、不持续绘制或刷新 UI。
- 有界缓存、队列、连接观察及任务并发；按需采集和分页，空闲无无意义定时醒来。网络必要保活、DNS/TUN 与真实连接不能牺牲正确性换取低占用。
- 每平台比较空闲、正常使用、大连接数、测速、切网及长期运行的 CPU、RSS/PSS、线程/FD、唤醒、网络流量和（设备可用时）电耗；记录基线和可重复测试方法。包体与运行时内存分开测量。未测数据不要声称已优化。

### Rust 体积对照

在 Linux x86_64 上使用 Rust 1.100.1，在 `platform/rust-desktop-app` 执行
`CARGO_INCREMENTAL=0 cargo build --release --locked --no-default-features`。
各次均采用仓库已有的 Linux 无界面服务配置，按 `lxseek-desktop` 文件字节数比较。
桌面 GUI 的默认开关、协议、锁文件和发布参数保持原样。此处未测量 APK 或桌面便携包。

| 变更 | 可执行文件大小 | 较上一步减少 |
| --- | ---: | ---: |
| `b1927358` 基线 | 2,681,704 B | — |
| 配置、规则和运行态 JSON 复用现有的字节切片解析器 | 2,674,920 B | 6,784 B |
| 共享订阅库只复制需规范化的条目，合并顶层字段后排序 | 2,674,280 B | 640 B |
| DNS 去重仅对最多 64 个临时校验值排序，策略键复用字符串集合 | 2,668,712 B | 5,568 B |

对照 `b1927358` 的 `checked_runtime`，普通、混合改写、批量改写及上限样本的输出逐字节相同。
上限样本含 4,096 个节点、32,767 条域名规则和 1 条兜底规则。另一个含 10 万条域名规则的超限样本仍返回 `Rules`。
原始订阅、DNS 策略优先级、强制安全字段和运行态大小限制由订阅库回归测试覆盖。
DNS 另对照 306 组合成输入，153 组接受并保留原始解析顺序，153 组返回相同的拒绝原因。
样本包括 IPv4、IPv6、UDP 默认端口别名、加密解析器、无效地址和 64 项边界。

在 `platform/rust-profile-import` 以相同 Rust 版本执行
`cargo build --lib --locked --release --target aarch64-linux-android`，
`librust_profile_import.rlib` 基线为 2,532,682 B，复用订阅条目后为 2,511,948 B，
简化 DNS 去重后为 2,479,410 B。该中间库包含编译器元数据，
最终 ARM64 APK 大小需单独核对 CI 构建记录。

### 单节点离线二维码回导边界

仅识别本客户端已可无损导出的独立 URI 形态（固定私密标签、单节点、
无 provider、无嵌套订阅）。照片识别后不立即写入；用户确认时创建新的
source 为空的 File 草稿，原订阅/选中节点/账户不变。Go 使用已有 share
转换、真实未应用配置验证；Rust 仅接受可无损表示的 HY2/AnyTLS：对本地
单条 URI 的旧转换器生成项做精确等价规范（十进制端口、缺省空字段、无
独立用户名的 AnyTLS 密码重复），现有 Rust 分享编码器重编码必须逐字节
等于原 URI，且 strict gate 通过。最终仍由真实 Meow 配置验证后再提交。
非空且不可支持的字段、歧义认证、Rust VLESS xudp、URL/账户订阅复制或
用户原生配置不做此规范化。无效/不支持给出提示，失败只释放本草稿，不
覆盖其他订阅。二维码识别、确认和转换均不请求外部网络，链接只在本地
内存/已授权私有草稿中使用。此阶段未提供第三方任意节点 URI、
相机扫码或真实设备端到端验收的声明。
