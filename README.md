# 蓝星网络 (LanXing Network)

蓝星网络是一款集成 V2Board 账户与订阅管理的网络代理客户端，源自 [ClashMetaForAndroid](https://github.com/MetaCubeX/ClashMetaForAndroid)。项目采用双内核路线：原 Go/Mihomo 继续稳定维护 Android ARM64 版本；新 Rust/[Meow](https://github.com/meow-rs/meow-rs) 以共享后台服务、版本化控制 API 和管理页面为基础，逐步扩展至多平台。现有 Android 用户配置、订阅与升级兼容性仍是优先保障事项。

**当前版本 v2.0.3（200048）** · [同一发布页](https://github.com/ojbkxc/ClashMetaForAndroid/releases/tag/v2.0.3) · [Go 正式 APK](https://github.com/ojbkxc/ClashMetaForAndroid/releases/download/v2.0.3/cmfa-v2.0.3-alpha-arm64-v8a.apk) · [纯 Rust 手动试用 APK](https://github.com/ojbkxc/ClashMetaForAndroid/releases/download/v2.0.3/cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-manual-preview.apk)

## 设计哲学与接手规范

**原生集成优先、可选扩展预留。** 迁移 Rust 的核心目标是同等功能下更强的真实运行性能、更少 CPU/内存/后台资源和更小实际安装体积。普通规则及已支持的基础功能原生内置；按新架构优先开发独立选装的 WASM 宿主和签名数据包，AI/AIGX 网关以可选连接器方式对接，核心只提供受控接口。

开发者与 AI 协作者请先阅读 [设计哲学](docs/DESIGN-PHILOSOPHY.md) 和 [接手规范](AGENTS.md)，避免重复开发、热路径插件化或误称实验结果已发布。

新架构开发中：[WASM 隔离与发布验收](docs/WASM-PLUGIN-ISOLATION.md)；独立 [公共 ABI](platform/rust-plugin-contract/README.md)、[签名安装管理](platform/rust-plugin-package/README.md)、[受限运行时库](platform/rust-plugin-runtime/README.md) 已通过 Linux amd64 锁定测试，暂未接入 Android 底包或发布可安装宿主。[可选扩展跨端 UI 候选](docs/OPTIONAL-PLUGIN-PRESENTATION-ADAPTER.md) 已通过离线 Web/Kotlin 测试，真实宿主缺失时隐藏入口。 [AIGX 可选宿主连接器](platform/rust-aigx-connector/README.md) 已实现离线安全事务，本机 [TLS 隔离测试](platform/rust-aigx-https/README.md) 与 [目的地授权策略](platform/rust-aigx-https/PRODUCTION-ADMISSION.md) 已通过合成测试，[虚构凭据一次性授权](platform/rust-aigx-https/VAULT-FIXTURE.md) 已在真实本机 TLS 测试中通过撤销与过期验证；真实 DNS、网关、系统密钥库与生产启用仍需验收。 [独立 Linux 执行层](platform/rust-plugin-execution/README.md) 在非 root Linux amd64 的真实内核和签名测试通过；Linux ARM64 真实 CI 也已通过。独立 [Linux 管理器](platform/rust-plugin-manager/README.md) 验证了签名包、终端确认与持久化回读；[本地展示桥](docs/OPTIONAL-PLUGIN-LOCAL-PRESENTATION-BRIDGE.md) 已通过实际签名管理回执与 Web/Kotlin 测试。首个 [Rust 编译 WASM 排行建议插件](platform/rust-plugin-rank-guest/README.md) 为 6,412 字节，Linux amd64 签名测试包隔离执行通过，十个对抗样本（最大 128 行）的最高燃料用量为 812,797 / 1,000,000（非真机性能数据）。独立 Linux CLI 已通过真实本机终端确认、签名包安装/更新/回滚与持久化回读测试，无默认可信根或后台服务。[离线发行材料工具](platform/rust-plugin-package/README.md) 已通过外部签名组装和实际文件竞争测试，不读取私钥、不自动发布。[Linux 本地只读 IPC](platform/rust-plugin-local-ipc/README.md) 服务端已通过 Linux amd64/arm64 原生 pathname 子进程测试，新的可信客户端通过本机测试，客户端 pathname 仍待原生 CI。[macOS 私有持久化原语探针](platform/rust-macos-store-probe/README.md) 已通过 Intel Mac 原生 Debug/Release 各7项测试，ARM64 原生 CI 仍待完成；不等同生产存储。[Windows 私有持久化原语探针](platform/rust-windows-store-probe/README.md) 经 AMD64/ARM64 交叉检查，仍需真实非提权 Windows 运行验证。[本地建议审阅](platform/rust-plugin-contract/README.md) 可经真实原生控制模型生成待人工审阅的 Plan，未赋予 AI 执行权限。[Linux 单次排行执行](platform/rust-plugin-manager/RANK-EXECUTION.md) 已在真实终端确认和签名隔离测试中验证原绝对审批期限、结果回读及不持久激活；Linux 双架构内核绝对期限已通过真实 CI；[显式离线 rank-once CLI](platform/rust-plugin-manager/RANK-CLI.md) 已在 amd64 通过 Debug/Release 各28项测试，不读取实时 VPN 数据，双架构完整执行验收仍待 CI。[独立 Linux 宿主及发行工具打包](docs/OPTIONAL-LINUX-PLUGIN-HOST-BUNDLE.md) 已验证非 root 私有安装、并存与原子防覆盖；管理专用 host 与独立 rank-host 分别打包；本机隔离源码快照验证三包实际安装、测试签名、终端授权、隔离执行和回读（9/9），不等同主线同源双架构、真实旧包升级或正式发行。[离线 rank_manifest 发行材料准备](platform/rust-plugin-release-prep/README.md) 已对真实6,412字节 WASM 生成内存中的规范清单及无签名待审阅字节，两次编译相同；无文件写入权限，真实发布者签名仍需独立授权。生产界面、发行签名及其他平台仍需验收；基础 APK 不加入这些组件。

## 产品路线、开发进度与技术架构

### 产品路线：双 Android APK + 一套 Rust 多平台核心

蓝星网络继续优先保证普通 Android 用户的使用体验，现有 Go/Mihomo 版长期维护，不因新 Rust 核心而弃用；Rust/Meow 则作为一套通用服务逐步拓展其他平台。所有新增形态为现代 **64 位** 构建目标，具体系统版本按真实验收公布，不承诺未测试的平台。

| 版本 / 平台 | 开发状态与方向 |
|---|---|
| Android APK（Go/Mihomo） | **已实现、稳定维护**，仅 `arm64-v8a`；现有包名 `com.lxseek.alpha`、签名/用户配置、V2Board 与订阅升级兼容继续保留，不增加 Go 桌面/服务端产品。 |
| Android APK（历史混合版 Rust/Meow） | **历史实验基线**，曾含 Go 导入辅助库；不是当前正式页下载项。 |
| Android APK（纯 Rust 内核） | **已签名手动试用版**：200048，ARM64，保留 Kotlin 界面、两份离线 Geo 与原包名/签名；配置处理和 Meow 共用一个原生库，无 Go 内核或辅助库。与 Go 不能同时安装，Rust 不会自动更新替换 Go；部分旧配置及分流仍不兼容，真机全功能未验收。[构建与验收](docs/PURE-RUST-PARITY.md) |
| Android Magisk / KernelSU（Rust/Meow） | **开发中、P0 独立候选**，计划新增第三种可选 ARM64 模块 ZIP：`Android-Magisk-v2.0.3-arm64-v8a.zip`。只为用户已授权的 Root 管理环境设计，不修改或取代两个 APK，不内置 Go 引擎，不添加权限规避；未进行真实 Root 装机/系统路由验证，未发布。 |
| Linux 无桌面服务（Rust/Meow） | **开发中**：独立服务、CLI、同源响应式 WebUI，计划 amd64/arm64 分包；已审核固定 Meow 上游服务和 CLI 主机构建与合成测试，不等于蓝星正式 Linux 产品。 |
| Linux 桌面、Windows、macOS（Rust/Meow） | **规划中**：原生 amd64/arm64 目标，分别适配系统网络、系统服务、权限、驱动、签名与安装卸载。 |
| Docker/NAS/OpenWrt、Android TV、iOS/iPadOS、HarmonyOS NEXT | **规划中**：基于通用核心选择平台适配，具体64位 ABI、设备能力、许可、分发及构建逐个平台验收。 |

当前唯一 GitHub v2.0.3 Release 同时包含 Go 正式包和纯 Rust 手动试用包；自动更新仍对应 Go。安装 Rust 前请断开 VPN、暂时关闭开机自启并备份设置，遇到不兼容配置不应清空设置。同构建号 Go 包保留供手动回退。开发候选、测试 APK 与 Root ZIP 不等同正式版。只支持 arm64-v8a 的 Android 构建保持现有 SDK 兼容要求，其余平台的最低版本未在本项目完成验收前不作承诺。

### 当前开发进度（核对基线，不是实时 CI 仪表盘）

- **已合入 main：** 基线 [d53c8dc](https://github.com/ojbkxc/ClashMetaForAndroid/commit/d53c8dce795039f745b96f80fbc16d415548bd19) 已完善双内核共享订阅管理、V2Board 绑定、工具/连接详情与真实活跃流量排行，并隐藏无真实正流量时的首页排行。Go 本地网站/应用分流及部分控制能力已进入代码和编译验收；Rust 本地分流目前仍有生产启用门槛，不因候选代码存在而宣称全部可用。相关功能以实际版本能力为准。
- **已发布与核验：** 同源码 [5899033](https://github.com/ojbkxc/ClashMetaForAndroid/commit/58990338a3ce1a1eb9c546afd4cb53c6d56253ff)、同历史签名及 build 200048 的实际公开 ARM64 APK：Go 26,055,951 B；纯 Rust 25,860,573 B（小 0.75%）。两包、SHA-256 sidecar、ABI和历史签名已独立下载复验；纯 Rust 仅 Meow 原生库，未包含 Go。真机全功能、覆盖安装和协议/分流等仍待验收；之前 40 MiB 级混合包为历史基线。
- **非 APK 实证进展：** Linux x86_64 的离线验证、typed control、生命周期/日志恢复、私有只读 IPC 已有真实主机 CI；响应式 Web UI 和投影合同已有离线 CI。尚未连接生产 HTTP 服务或完成 Linux 系统网络/服务集成。基线 ec4a04c 的 Linux AMD64／ARM64 库实际交叉构建与 ELF、SHA-256 验包均通过；仅 AMD64 执行了合成运行测试，ARM64 尚未实机运行，均不是可安装守护进程。Android Magisk/KernelSU 有独立生命周期/控制候选和 ARM64 API24 明确 build-only CLI 证据，不包含 TUN/透明代理/系统服务，不能刷入。Windows、macOS、iOS、HarmonyOS NEXT 仍为平台适配目标，尚无可安装产品。
- **体积实验：** 同源纯 Rust `opt-level=s` 单变量未签名 APK 由 25,792,634 B 降至 20,994,426 B（-18.60%）；951 项非内核文件与压缩内容一致，协议特性及原始 Geo 数据未移除。运行时性能、真机协议行为仍待验证，实验未替换默认编译或公开发布资产。
- **历史排行开发：** 两种 Android 内核共享本地按订阅隔离的聚合历史账本、今日／本月／上月、清除确认和首页外观。复用前台排行采样，不增加常驻轮询；与运营商真实用量独立，未采样的过去不能补算。源码接线与合成验收不代表已发布、已真机验证。详见 [历史流量统计](docs/TRAFFIC-HISTORY-TRANSPORT.md)。
- **发布边界：** 保留现有版本号、tag、包名、签名及升级逻辑；本轮文档/候选验证不触发正式发布。后续只有实际 ARM64 构建、完整性/身份验收和相应设备测试完成，才评审新增发布资产。Android Magisk ZIP 不由 APK 更新器安装。

### 整体架构与实现方案

应用采用三层架构，保持通用与平台专属能力分离：

1. **Rust 共享引擎与控制层**：采用固定版本核心、配置与版本化 typed API、真实状态/回执、节点选择、分流和工具数据模型；可移植的本地状态与操作严格区分 owner/profile/generation。Go Android 保留自己的实际连接与兼容能力，不偷偷切换核心。共享控制库当前只建立受限领域契约，实际宿主接线及新增命令逐项验收。
2. **平台宿主层**：Android 原 APK 保留 VpnService、JNI/Binder 与授权；Magisk/KernelSU 使用单独的 Android 原生 Rust 模块宿主、授权安装、独立私有配置、显式启停及恢复；Linux 无桌面独立 daemon/服务，桌面系统代理、PAC、TUN、驱动及服务由各 OS 分开适配。开机恢复默认遵循已有用户选择、有效配置、系统授权和实际先前运行状态；不绕过权限、不自动进行 Root 安装、也不强行停止其他 VPN 或服务。模块初版没有整机透明接管。
3. **表现层**：现有 APK 保留原生 ChatGPT 风格界面，竖屏、横屏、小窗和分屏按实际宽高、系统字体、键盘及安全区域自适应，不重写为 WebView；未来 Linux headless、Linux/Windows/macOS 桌面管理共用同一响应式 Web 页面代码、组件/状态模型及适配逻辑，手机与 PC 浏览器均可使用同一页面，不维护两套后端。不因移动浏览器支持而默认开放局域网或公网。CLI、原生 UI、Web 及未来工具使用同一受限能力/回执。

功能入口由**实际能力声明**决定，而非平台名或图标写死。已实现且有权限时才展示可操作入口；未验证/unsupported 隐藏，不伪造状态。业务层共用订阅、规则/节点、连接与工具的设计模型；桌面参考 Sparkle 的系统代理/PAC、托盘、快捷键、窗口、系统服务等独有能力，Android Root 专属模块安装/升级/禁用/卸载等主要参考 Surfing，原 APK 则独立保留 Android VPN 权限与既有 UI。Linux headless 不引入桌面窗口能力。参考项目并不等于本项目已支持，独有功能按具体平台权限、可恢复性和真实数据逐项接入。

未来预留 **AI 控制**：不内置常驻 AI 模型，不默认运行额外服务，不向模型泄露账户、节点、订阅凭据、历史连接等秘密。与普通 UI 共用本地授权、Read → Plan → 可信确认 → Apply → Verify → Undo 的受限 typed API；未支持的操作不可执行，未知状态不能假作成功，不提供任意 shell、系统权限或未经批准的远程控制。

### 共享功能与近期实施清单

- 账户与订阅：V2Board 登录、已确认套餐、同步与失效保护、多格式配置识别及转换；原始规则和上一份有效订阅保留。获取不到真实套餐名就不展示，不以域名或邮箱代替。单节点链接与二维码、扫码导入按两内核真实能力接通。
- 路由：网站/应用共用选择控件，可选择固定节点、已有分组或从当前订阅同一地区的已验证节点做故障转移。地区列表与代理页使用同一分类。固定节点不自动更换；同地区全部不可用则报告不可用，不跨地区或自动直连；不新增一个网站同时拆分多条线路的功能。读取原订阅规则优先级与实际生效回执。
- 工具与统计：连接详情/命中规则、DNS状态及缓存、按应用/网站/线路流量排行、Wi-Fi/移动网络区分、出口 IP/IPv6 与 NAT 检测按真实数据逐项支持；首次无真实已记录流量隐藏排行；已保存历史时保留卡片与三周期选择、清除入口，出口 IP 在当前节点附近简洁展示。无法可靠读到的数据标为未知，不造数据。
- 服务和资源：各适配层独立处理开机启动（普通应用默认开启并可关闭，保留已有选择；必须具备授权和有效配置，Root 初次启用需明确同意）、停止与重启恢复。精简 Web 静态资产、共享配置解析与控制服务，按平台验证实际安装包、CPU/RSS、FD、电量，不运行没有必要的后台任务。
- 可扩展性：Windows/Linux/macOS 桌面和 Linux 无桌面首先验证各自 amd64/arm64；手机及其他现代 64 位平台按能力和真实签名/构建逐步接入，不兼容 32 位。宽屏、窄屏、横竖屏用同一响应式组件；功能能力差异留给宿主，并通过 capability 描述提供给 UI 与 AI。

### 设计目标与验收

简洁、自然、紧凑、易操作；白/浅灰与炭黑/深灰双主题、真实连接与生效状态、统一字体/控件以及可读的节点编号、延迟、流量和套餐。实现目标是高性能低资源；独立验证包体与 CPU/RSS、线程/FD、唤醒、电量，不以包体或一次测速冒充运行性能。Android 320/360/393/412dp、大字体、横竖屏、小窗、两列/三列；未来 Web/桌面按实际视口移动端与 PC 共用响应式代码和真实能力，测试缩放/键盘/触屏/深浅色。无设备实测明确标注，不把模拟 UI 图当真机结果。

详细方案与源码证据：

- [ARM64 双内核兼容和发布验收](docs/DUAL-CORE-ACCEPTANCE.md)
- [Rust 多平台路线](docs/RUST-PLATFORM-BOUNDARY.md)
- [Rust Android APK 瘦身路线与手动 A/B 试验](docs/RUST-APK-SIZE-ROADMAP.md)
- [Sparkle 平台研究及 AI 控制架构](docs/SPARKLE-PLATFORM-DESIGN-REVIEW.md)
- [Android Magisk/KernelSU 平台计划、Surfing 重点研究与测试矩阵](docs/ANDROID-MAGISK-PLATFORM-PLAN.md)
- [Magisk 与跨平台响应式 UI、控制回执设计](docs/ANDROID-MAGISK-UX-AND-CONTROL.md)
- [Rust 离线配置验证 host](platform/rust-host/README.md)
- [Rust 离线进程监督（仅合成/配置验证，不是运行服务）](platform/rust-host/OFFLINE-SUPERVISOR.md)
- [共享响应式 WebUI 离线候选（未接真实服务）](platform/web-ui/README.md)
- [数字地球首页总开关](docs/HOME-GLOBE.md) · [离线地图素材与几何](docs/HOME-GLOBE-ATLAS.md)
- [Rust 本地事务日志与恢复候选](platform/rust-host/HOST-JOURNAL.md) · [WebUI 只读投影契约](platform/rust-web-projection/README.md)
- [固定 Meow 路由离线可行性验证（不启生产地区转移）](docs/RUST-REGION-PINNED-TUNNEL-FEASIBILITY.md)
- [Magisk 生命周期纯领域模型](platform/rust-module-lifecycle/README.md)
- [Magisk 受限控制契约与桥接测试](platform/android-module-control/README.md) · [集成验证](platform/android-module-bridge-tests/README.md)

## 功能特性

### V2Board 集成

- **账户登录** — 从首页进入 V2Board 登录页，使用 Android Keystore 保护本地会话；按前端与 API 的实际来源绑定验证，来源变更重新登录，不向其他域名转移旧凭据。
- **多账户与订阅** — 以已验证的面板来源、账户及订阅身份管理对应配置；优先使用已绑定订阅 UUID，否则精确匹配订阅地址。不同面板的同名账号不视为同一账户。
- **订阅同步** — 支持手动和按用户设置的定时同步，验证新配置后更新，失败保留上一份有效配置；同步过程中若用户手动切换订阅，不自动撤销该选择。
- **多域名可用性** — 登录前核对已配置的前端/API 地址；登录后请求保持已验证的来源范围，不依赖未经验证的跨域回退或重定向。
- **账户和订阅信息** — 首页展示当前连接状态、实际线路、流量和经验证的套餐/到期/余额信息；未知套餐不以域名、邮箱或配置名称代替，未验证余额不显示为真实金额。
- **用户中心** — 保留现有 V2Board 账户页面和帮助资料；两内核的共享账户/订阅交互持续验证与完善。

### 代理核心能力

以下为原 Go 版既有功能；Rust 版按预览兼容范围逐项验证。

- 支持 Shadowsocks、VMess、VLESS、Trojan、Hysteria2、TUIC、WireGuard 等主流协议
- Go 版基于 mihomo，兼容 Clash Meta 配置格式；Rust 版基于 Meow，兼容性按实际已验证协议、配置项和导入结果为准。
- TUN 模式全局代理（需 VPN 权限）
- 规则路由、DNS 覆盖、Fake-IP 等高级功能
- 支持 GeoIP / GeoSite 数据库进行地域分流

## 项目结构

```
ClashMetaForAndroid/
├── app/                    # 主应用模块
│   └── src/main/
│       ├── java/           # Activity、Service、工具类
│       ├── res/            # 资源文件
│       └── assets/         # 内置资源（about.html、geo 数据）
├── core/                   # 核心代理模块
│   └── src/
│       ├── foss/golang/    # Go 原生代码（mihomo 内核，外部依赖不修改）
│       │   └── clash/
│       │       ├── adapter/
│       │       │   ├── inbound/      # 入站适配器（HTTP/HTTPS/SOCKS5）
│       │       │   ├── outbound/     # 出站协议（VLESS/VMess/Trojan/Shadowsocks等）
│       │       │   ├── outboundgroup/ # 出站组（负载均衡/故障转移/URL测试）
│       │       │   └── provider/     # 订阅提供者
│       │       ├── common/           # 公共工具（缓存、并发、网络工具）
│       │       │   ├── arc/          # ARC 缓存
│       │       │   ├── atomic/       # 原子操作
│       │       │   ├── lru/          # LRU 缓存
│       │       │   ├── net/          # 网络工具
│       │       │   └── pool/         # 对象池
│       │       ├── component/        # 组件（加密、证书、DNS等）
│       │       │   ├── age/          # age 加密
│       │       │   ├── ca/           # CA 证书管理
│       │       │   ├── cidr/         # CIDR 处理
│       │       │   ├── dialer/       # 拨号器
│       │       │   ├── fakeip/       # Fake-IP
│       │       │   └── geodata/      # GeoIP/GeoSite
│       │       ├── config/           # 配置解析
│       │       ├── constant/         # 常量定义
│       │       ├── dns/              # DNS 模块
│       │       ├── hub/              # 核心 Hub
│       │       ├── log/              # 日志系统
│       │       ├── rule/             # 规则引擎
│       │       ├── tunnel/           # 隧道模块
│       │       └── transport/        # 传输层（WebSocket/HTTP2/QUIC）
│       ├── main/golang/    # Go JNI 桥接层（可修改）
│       │   └── native/
│       │       ├── optimize/         # 网络优化（TCP参数/连接池/DNS缓存）
│       │       │   ├── socket_optimize.go  # Socket 参数优化
│       │       │   ├── tcp_pool.go         # TCP 连接池
│       │       │   ├── hook.go             # 优化钩子
│       │       │   └── optimizer.go        # 优化器主类
│       │       ├── bridge.c          # C 桥接
│       │       ├── delegate/         # 代理委托
│       │       ├── main.go           # Go 入口
│       │       └── tun.go            # TUN 模块
│       └── main/cpp/       # C JNI 桥接层
├── service/                # 后台服务模块
│   └── src/main/java/      # ClashService、TunService、ProfileManager
├── design/                 # UI 设计模块
│   └── src/main/
│       ├── java/           # Design 类（Activity UI 层）
│       └── res/            # 布局、样式、国际化资源
├── common/                 # 公共工具模块
├── v2board/                # V2Board 集成模块
│   └── src/main/java/      # 配置管理、会话、同步逻辑
└── hideapi/                # Android 隐藏 API 访问
```

### 目录说明

| 目录 | 说明 | 是否可修改 |
|------|------|-----------|
| `app/` | Android 主应用模块 | ✅ 可修改 |
| `core/src/foss/golang/` | mihomo 内核代码（Git 子模块） | ❌ 外部依赖，不修改 |
| `core/src/main/golang/` | Go JNI 桥接层和优化代码 | ✅ 可修改 |
| `core/src/main/cpp/` | C/C++ JNI 桥接层 | ✅ 可修改 |
| `service/` | 后台服务模块 | ✅ 可修改 |
| `design/` | UI 设计模块 | ✅ 可修改 |
| `v2board/` | V2Board 集成模块 | ✅ 可修改 |

## 环境要求

| 依赖 | 版本要求 |
|------|----------|
| Android SDK | compileSdk 35，minSdk 21 |
| JDK | OpenJDK 21 |
| NDK | 29.0.14206865 |
| Go | 1.26（与工作流一致） |
| CMake | 3.0+ |
| Gradle | 8.10.2（使用仓库内的 Wrapper） |

## 快速开始

### 1. 克隆项目

```bash
git clone --recurse-submodules https://github.com/<your-org>/ClashMetaForAndroid.git
cd ClashMetaForAndroid
```

> 如已克隆但未拉取子模块：`git submodule update --init --recursive`

### 2. 配置环境

在项目根目录创建 `local.properties`：

```properties
# Android SDK 路径（必填）
sdk.dir=/path/to/android-sdk
```

### 3. 配置 V2Board

编辑项目根目录的 [`v2board.properties`](v2board.properties) 文件（与 `build.gradle.kts` 同级）：

```properties
# 主前端 HTTPS origin（用于打开登录/仪表盘）
v2board.server.url=https://your-domain.com

# 备用域名列表（可选，逗号分隔，主域名不可用时自动逐个探测）
v2board.server.domains=https://domain1.com,https://domain2.com,https://domain3.com

# 前端与真实 API 分域部署时配置 frontend=api，多个映射以英文逗号分隔
# 未列出的前端默认使用同域 API
v2board.server.api_map=https://your-domain.com=https://api.your-domain.com

# 订阅同步间隔（可选，单位：分钟，默认 1440 = 24 小时）
v2board.sync.interval=1440

# 应用显示名称（可选，仅用于内部标识）
v2board.app.name=蓝星网络
```

#### 多域名配置说明

多域名通过 `v2board.server.domains` 字段配置，**多个 URL 用英文逗号 `,` 分隔**，不要有空格。

**配置示例**（实际项目中的写法）：

```properties
# 主域名 + 2 个备用域名
v2board.server.domains=https://jc.lxseek.com,https://go.lxkjzh.top,https://cdn.lxkjzh.top
v2board.server.api_map=https://jc.lxseek.com=https://cdn.lxseek.link
```

**域名回退逻辑**（运行时自动执行）：

```
1. 登录前仅匿名探测已配置的前端/API 对（API 必须返回真实 JSON；分域时也核对前端网页）
2. 登录后绑定已验证的前端及 API origin；认证请求不跟随重定向或跨域回退
3. API 域名变更时更新 api_map 后重新登录，旧订阅仍保留
4. 全部探测失败 → 提示用户检查网络或面板配置
```

> **注意**：修改此文件后需重新编译 APK 才能生效。配置在构建时注入 `BuildConfig`。`ConfigManager` 也支持应用私有目录 `.env` 中的 `V2BOARD_API_MAP` 覆盖。变更接口域名时同步修改前端的公开 API 配置和 `v2board.server.api_map`，保证 HTTPS/CORS 正常。不会从网页脚本自动信任新域名或向新域名迁移旧凭据。

### 4. 配置签名（可选，发布时需要）

#### 本地开发

创建 `signing.properties`：

```properties
keystore.password=<password>
key.alias=<alias>
key.password=<password>
```

签名文件放置于项目根目录，命名为 `release.keystore`。

#### GitHub Actions 自动签名

**配置优先级**：`GitHub Secrets` > `.env 文件`

如果设置了 GitHub Secrets，会使用 Secrets 的值；否则从 `.env` 文件读取。

**方法一：使用 GitHub Secrets（推荐）**

在 GitHub 仓库的 `Settings → Secrets and variables → Actions` 中添加以下 Secrets：

| Secret 名称 | 值 |
|------------|-----|
| `SIGNING_STORE_PASSWORD` | 密钥库密码（如 `ojbkxc`） |
| `SIGNING_KEY_ALIAS` | 密钥别名（如 `ojbkxc`） |
| `SIGNING_KEY_PASSWORD` | 密钥密码（如 `ojbkxc`） |
| `V2BOARD_SERVER_URL` | 前端域名（如 `jc.lxseek.com`） |
| `V2BOARD_SERVER_DOMAINS` | 域名列表（如 `jc.lxseek.com`） |

**方法二：使用 .env 文件（适用于本地测试）**

创建 `.env` 文件：
```env
SIGNING_STORE_PASSWORD=ojbkxc
SIGNING_KEY_ALIAS=ojbkxc
SIGNING_KEY_PASSWORD=ojbkxc
V2BOARD_SERVER_URL=jc.lxseek.com
V2BOARD_SERVER_DOMAINS=jc.lxseek.com
```

> **注意**：
> - CI 会自动生成签名密钥库，无需手动上传 `release.keystore` 文件
> - 确保三个签名配置的值完全一致（建议都使用相同的值）

### 5. 配置前端域名（可选）

#### 本地开发

在仓库根目录 `v2board.properties` 中配置：

```properties
v2board.server.url=https://jc.lxseek.com
v2board.server.domains=https://jc.lxseek.com,https://backup.lxseek.com
v2board.server.api_map=https://jc.lxseek.com=https://cdn.lxseek.link
```

> **注意**：建议使用完整 HTTPS origin；API 映射必须明确包含 HTTPS，不能使用 URL 路径、查询参数或不受信任的转发地址。

#### GitHub Actions

在 GitHub Secrets 中添加：

| Secret 名称 | 值示例 |
|------------|--------|
| `V2BOARD_SERVER_URL` | `jc.lxseek.com` |
| `V2BOARD_SERVER_DOMAINS` | `jc.lxseek.com,backup.lxseek.com` |

> **注意**：建议使用完整 HTTPS origin；API 映射必须明确包含 HTTPS，不能使用 URL 路径、查询参数或不受信任的转发地址。

### 6. 编译

```bash
./gradlew app:testAlphaDebugUnitTest app:assembleAlphaRelease
```

编译产物位于 `app/build/outputs/apk/alpha/release/`。正式发布时对 APK 校验包名、版本号、ARM64 架构和签名证书，并附上 SHA-256 校验文件。

## 架构说明

### V2Board 登录流程

以下为业务流程示意，实际以已验证域名来源、Android Keystore 会话、当前账户及订阅 UUID/精确URL匹配为准，不会仅凭邮箱跨面板合并，也不会撤销同步期间的用户手动切换。

```
首次安装
  → 启动 App → 首页选择账号登录或手动导入订阅
  → 打开 V2Board 登录页（WebView）
  → 用户登录 → JS Bridge 捕获 auth_data
  → 验证面板会话并由 Android Keystore 保护凭据
  → 自动同步订阅 → 进入主页

再次启动
  → 直接进入主页，按需刷新账号和订阅信息
  → 点击 Logo 进入账户时才加载 WebView

WebView 加载时
  → 在 onPageStarted 中自动注入已保存的 auth_data 到 localStorage
  → 前端路由守卫检查到登录状态 → 自动跳转仪表盘
  → 无需用户重新登录
```

### 多账号订阅管理

以下为业务流程示意，实际以已验证域名来源、Android Keystore 会话、当前账户及订阅 UUID/精确URL匹配为准，不会仅凭邮箱跨面板合并，也不会撤销同步期间的用户手动切换。

```
用户 A (user@example.com) 首次登录
  → 创建订阅配置：蓝星
  → 当前选择未改变时尝试激活

用户 B (other@test.com) 登录
  → 检测到邮箱不同 → 创建订阅配置：蓝星1
  → 当前选择未改变时尝试激活

用户 A 再次登录（切换回）
  → 检测到邮箱相同 → 更新订阅配置：蓝星
  → 当前选择未改变时尝试激活
```

> **注意**：订阅命名基于 `v2board.properties` 中的 `v2board.app.name` 配置，默认为"蓝星"。

### 域名回退机制

```
1. 未登录时根据 v2board.server.url、v2board.server.domains 与 v2board.server.api_map 匿名探测
2. 登录后保持该前端/API 对；不自动向其他域名转发认证信息
3. 映射变更后重新登录，已安装的订阅不清空
4. 全部失败 → 提示检查网络或配置
```

### V2Board 模块说明

| 文件 | 职责 |
|------|------|
| `ConfigManager.kt` | 统一配置管理，从 `v2board.properties` 读取配置 |
| `V2BoardConfig.kt` | 多域名配置、同步间隔管理 |
| `V2BoardSession.kt` | 加密登录态（Android Keystore）、前端/API 双 origin 与邮箱→订阅 UUID 映射 |
| `V2BoardSync.kt` | 域名回退、API 调用、单例管理、fetchSubscribeUrl / fetchUserInfo |
| `V2BoardActivity.kt` | WebView 壳（登录/用户中心/套餐/关于/知识库）、JS Bridge 实现 |
| `V2BoardAutoSync.kt` | 订阅自动同步到 Profile、多账号检测与配置创建/更新 |
| `V2BoardDesign.kt` | WebView UI 层、配置 |

### 更新地址接口格式

域名更新地址应返回如下格式的 JSON：

```json
{
  "domains": ["https://new-domain1.com", "https://new-domain2.com"],
  "update_url": "https://new-update-server.com"
}
```

## 安装与升级

Android 仅构建 `alpha`，包名固定为 `com.lxseek.alpha`，支持 `arm64-v8a`。当前正式下载链接以发布页为准；Go 与 Rust 是独立编译的替代 APK，而不是同一运行进程并行双内核。Rust 测试产物不等于正式签名发布，覆盖升级前保留现有订阅并核实对应版本。

以下为历史升级兼容说明：

v2.0.3（内部版本号 200042）沿用 `com.lxseek.alpha` 包名和原签名，可覆盖同包名的旧 v2.0.3 和 v2.0.4（200032）安装。旧 v2.0.4 按版本名称判断更新，需要先从正式发布页手动覆盖安装一次。早期不同包名的安装需单独安装，确认订阅迁移成功后再处理旧应用。

## 依赖说明

| 组件 | 用途 |
|------|------|
| [mihomo](https://github.com/MetaCubeX/mihomo) | 代理核心引擎（Git 子模块） |
| OkHttp | 网络请求（V2Board API、订阅同步） |
| Room | 本地数据库（代理选择、导入记录） |
| Kotlin Serialization | JSON 序列化 |
| kaidl | AIDL 接口代码生成 |
| AndroidX | 基础 UI 组件 |

## 许可证

本项目基于 [GPLv3](LICENSE) 许可证发布。

贡献代码即表示您同意将代码合并至项目的闭源分支，其余条款遵循 GPLv3 协议。详见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 更新日志

### v2.0.22
- **多账号支持**：通过邮箱自动识别用户，同一邮箱更新订阅，不同邮箱创建新订阅配置
- **登录优化**：WebView 加载时自动注入 localStorage，消除重复登录需求
- **UI 优化**：主界面卡片布局优化，流量显示简写格式（↑1.2M ↓3.4G）
- **信息同步**：切换账号后自动重新获取用户信息（套餐、到期时间、余额）
- **编译修复**：移除废弃的 WebView API，适配最新 Android SDK
- **网络优化**：
  - TCP 参数增强：添加 TCP_QUICKACK（快速ACK响应）、SO_KEEPALIVE（连接保活）、增大缓冲区（256KB/128KB）
  - 连接超时控制：添加 15 秒默认超时，避免无限等待
  - DNS 缓存预热：支持并行预取多个域名的 DNS 解析结果

### v2.0.21
- **首次登录引导**：新增欢迎弹窗，点击"知道了"后自动打开登录页面
- **UI 细节优化**：
  - 运行状态卡片右侧显示套餐名称和到期日期
  - 代理模式卡片只显示模式名称
  - 配置卡片显示激活状态（配置：已激活/未激活）
- **图标替换**：运行状态图标从打勾改为闪电图标
