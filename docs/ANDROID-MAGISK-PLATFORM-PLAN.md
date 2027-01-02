# Android Magisk / KernelSU 模块平台方案与验收门槛

> **架构提案及 P0 候选合并契约，非支持清单、非安装教程、非发布公告。** 本文来源为静态源码、Git 提交及官方 Release 资产列表。没有 Root Android 真机，未执行任何参考仓库的安装、Root 服务或系统路由脚本；尚不能确认模块装机、权限、网络接管或卸载恢复正确。本项目继续维护原有 Go Android APK 和 Rust Android APK，第三种 Android ARM64 Root 模块只使用 Rust 核心，不将 Go 迁移到 Root 形态。

## 1. 基线与参考来源

本项目 `ojbkxc/ClashMetaForAndroid` 的审查基线为 main `d53c8dce795039f745b96f80fbc16d415548bd19`，通过远端 refs/heads/main 实际核对。文件及行号以固定提交为准，不认为后续同事尚未合并的工作已经生效。以下四仓库均通过 GitHub 仓库元数据和远端 main 核对；当前公开 Release 的资产名称由官方展开资产页面读取，未下载或执行资产。公开 Release 与 main 不要求同一提交，不能混为一谈。

| 参考仓库、固定 main SHA | 实际公开 Release 及平台资产命名 | 借鉴重点 |
|---|---|---|
| [GitMetaio/Surfing](https://github.com/GitMetaio/Surfing/tree/b9d6fc2c2be2427561e74de8725b4cbe364b6741) `b9d6fc2c2be2427561e74de8725b4cbe364b6741` | [v7.10.0](https://github.com/GitMetaio/Surfing/releases/expanded_assets/v7.10.0)：`Surfing_v7.10.0_release.zip` | 主参考：模块管理、配置与安装目录、启动/禁用/停止、事件响应、Web/APP 独立管理面。 |
| [ojbkxc/lucky_Magisk](https://github.com/ojbkxc/lucky_Magisk/tree/e2ca2b5e394a4346f11322675de50d6d37ec2c4f) `e2ca2b5e394a4346f11322675de50d6d37ec2c4f` | [v1.0.1](https://github.com/ojbkxc/lucky_Magisk/releases/expanded_assets/v1.0.1)：`Lucky-Magisk-1.0.1.zip` | 轻安装包装、数据与二进制隔离；不要把进程存在当成真实就绪。 |
| [ojbkxc/RustSync](https://github.com/ojbkxc/RustSync/tree/9b8ebbed7d28c238cad5766b752f7e2f74439006) `9b8ebbed7d28c238cad5766b752f7e2f74439006` | [v1.0.3](https://github.com/ojbkxc/RustSync/releases/expanded_assets/v1.0.3)：`RustSync-Magisk-1.0.3.zip`、`RustSync-app-1.0.3-android-arm64-v8a.apk`，另有 Linux、macOS、Windows 和 Docker 资产。 | Android 原生 Rust ABI、独立 Rust server 与不同平台打包、共用 UI 模型。 |
| [ojbkxc/TaskMod](https://github.com/ojbkxc/TaskMod/tree/ce7909b3f3d976502899276a1d5db686bd86fd49) `ce7909b3f3d976502899276a1d5db686bd86fd49` | [v1.0.17](https://github.com/ojbkxc/TaskMod/releases/expanded_assets/v1.0.17)：`TaskMod-1.0.17.zip`、`TaskMod-app-1.0.17.apk`、`TaskMod-v1.0.17-release.apk`。 | 服务模块和 Android 管理器的独立交付；Root 权限、状态和 UI 边界必须重新设计。 |

Surfing 是首要设计参考，但不能把其网络行为与安装脚本等同于本项目需求；Surfing 的固定 [LICENSE](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/LICENSE) 为 GPLv3，不应直接复制其代码或其他有许可证约束的实现。复用可理解的架构思想，保留自身代码及许可；直接使用任何第三方资源前核对来源、许可证、修改及重新分发义务。当前 Meow FFI 锁定 meow-android `e182554db37682b81204f56c4960fec6e677ef6e`、meow-rs v0.34.1 `5ace53975cb654b8d26b7359bbe7390cb2c7ef61`，以实际 lock 对账为准，不能自动换成“latest”。

## 2. 重点学习 Surfing：实际调用链与应取舍的功能

下表均为固定提交 `b9d6fc2c…` 的静态证据，不给出可直接运行的权限或路由脚本，不复制其系统修改行为。

| 模块/真实源码证据 | 可学习的设计 | 风险及我们的取舍 |
|---|---|---|
| [module.prop:1–7](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/module.prop)：稳定 ID、versionName v7.10.0、versionCode 1656、更新入口 | 固定产品 ID 与可读版本分离；独立 ZIP | 更新源不因有 URL 即可信；我们初版无 module 自动更新、无 Root 自动安装；以严格单调整数和签名清单验收。 |
| [customize.sh:3–29](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/customize.sh#L3-L29)：安装阶段检测 Manager、KernelSU 版本、运行环境与不同服务位置；[97–173、223–327](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/customize.sh#L97-L327) 导入备份、安装管理 APK、保留部分配置、迁移服务与旧路径 | 有明确不支持环境提示，安装/升级步骤可分离；配置与二进制版本分别管理 | 其 Root 安装 APK、处理其他包、跨目录移动、直接读取 shell 配置不照搬。我们的独立模块不自动安装/卸载管理 APP、不改其他模块，不允许未受信配置变成可执行脚本。 |
| [Surfing_service.sh:8–28](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/Surfing_service.sh#L8-L28) 将重入标记、boot-ready 等待与 start 解耦；[30–39](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/Surfing_service.sh#L30-L39) 初始化状态、处理 hosts | 启动应等待适当系统阶段；避免重复启动；私有运行态目录 | 不照搬全局 hosts 挂载、无界等待、全局启动钩子与脚本加载状态。单 owner/epoch、明确期望运行状态、有限等待，超时失败保留已知状态，不阻塞开机。 |
| [start:13–54](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/start#L13-L54)：等待可用阶段，检查 disable/manual 标记；[service.lock](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/service.lock) 串行入口 | 用户手动停用后不能自启；启动/停止/升级同一所有权 | 文件标记及简单锁本身不是 operation/owner receipt；我们的 supervisor 需有严格 owner identity 和 generation，管理器移除/禁用触发停止，竞态必须合成与真机验证。 |
| [box.service:41–129](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/box.service#L41-L129) 启动锁、进程检查、端口就绪；[169–243](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/box.service#L169-L243) 处理端口占用、启停 | 状态至少区分启动、监听、就绪、停止；有界启停 | 端口占有或 PID 存在不等于引擎及配置就绪；其按占用者/名称杀进程有误伤风险，不采用。端口冲突 → 明确拒启、不杀别的进程；进程操作只属于该 owner 实际启动并验证的实例。 |
| [box.inotify:45–104](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/box.inotify#L45-L104) disable 标记去抖与检查；[watchers](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/watchers) start/stop/status；[ctr.inotify:358–405](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/ctr.inotify#L358-L405) 禁用/manual 优先及网络变化恢复 | 事件驱动比持续轮询更轻；重新确认当前意图再恢复；可见状态 | 不采用后台高频唤醒、宽匹配杀进程、无界自动恢复、监视整个设备。P0/P1 可用显式状态变化及有界本机 supervisor；实际 Android 通知与权限模型独立评审。 |
| [net.inotify:41–108](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/net.inotify#L41-L108) 网络变化后规则/连接处理 | 区分网络变化与引擎实际代次，按事件触发必要重评估 | 存在无 secret 控制请求路径及连接整体删除操作，不迁移；共享控制层必须认证、有作用域、有真实回执，不凭事件默认终止用户连接。 |
| [box.iptables:47–82](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/box.iptables#L47-L82) 系统网络能力探测及全局设置；[986–1112](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/scripts/box.iptables#L986-L1112) IPv6 状态处理 | 网络能力和恢复属于 Android Root host 的独立审查，不能变成共享核心默认行为 | 本轮不实现透明网络接管、热点转发、全局系统 DNS/IPv6/防火墙改写或权限规避。系统原值与其他网络服务必须保留；未来明确授权、可撤销、单一 owner、严格隔离和设备验收均不可省略。 |
| [uninstall.sh:3–22,58–91](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/uninstall.sh#L3-L91)：全局配置恢复、删除模块关联数据、延后卸载 APK | 有显式卸载入口是正确方向 | 固定值恢复不是原值恢复；按名称删除其他 APK、数据目录或其他模块不可采用。仅清理自身确证资源；默认保留用户配置，彻底清除需用户明确选择；未知冲突停止并提示。 |
| [build.sh:5–71](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/build.sh#L5-L71) 获取核心和前端；[release.yml:3–37](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/.github/workflows/release.yml#L3-L37) 发布构建 | 分离核心、静态面板、平台包和 Release 工作流 | 不在安装机下载 latest，不引入未固定下载和来源不明二进制，不让本次验证工作流自动发布。固定源码、工具链、lock、license 及摘要，构建后严格验包。 |

另三项风险必须明示：Surfing 的安装器和全局启动脚本承担的 lifecycle 责任大于 Manager 自己的模块目录，不能直接用 install 成功代表运行或退出；`box.iptables` 内的全局内核参数、安全策略/连接状态处理与 `Surfing_service.sh:66–97` 特定设备全局防火墙调整不属于本项目实现。其 [webroot/index.html](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/webroot/index.html) 是本机页面入口，而 [box_bll/clash/config.yaml:12,26–29](https://github.com/GitMetaio/Surfing/blob/b9d6fc2c2be2427561e74de8725b4cbe364b6741/box_bll/clash/config.yaml#L12-L29) 默认允许 LAN、控制面全接口监听、空凭据及远程面板下载，虽然文档有相应说明，也绝不能移植这些默认配置。管理面本身要证明认证、访问范围和真实服务状态。

学习 Surfing 的最终用户体验目标：安装和启停入口易找，服务状态真实、错误可解释，配置和服务管理独立，不要求普通用户手改 Root shell。若未来需要管理 APP 或静态网页，只做同一受限控制契约的客户端；不能把 Surfing 的权限级别、网络控制覆盖范围、透明接管能力或 UI 上的状态直接当成我们的已实现功能。

## 3. 另外三份参考的边界

- Lucky：固定源 [customize.sh](https://github.com/ojbkxc/lucky_Magisk/blob/e2ca2b5e394a4346f11322675de50d6d37ec2c4f/customize.sh)、[service.sh](https://github.com/ojbkxc/lucky_Magisk/blob/e2ca2b5e394a4346f11322675de50d6d37ec2c4f/service.sh)、[build.yml](https://github.com/ojbkxc/lucky_Magisk/blob/e2ca2b5e394a4346f11322675de50d6d37ec2c4f/.github/workflows/build.yml) 可见预置二进制打包、独立配置/日志路径、开机等待与进程守护。它没有已验证卸载事务、可靠健康证明、签名清单、可审计鉴权，也会全局修改临时目录；禁止照搬。README 声称远程 Web 不证明实际安全控制，仓库没有可核对的完整后端/前端实现。
- RustSync：固定 [scripts/build-magisk.sh:39–118](https://github.com/ojbkxc/RustSync/blob/9b8ebbed7d28c238cad5766b752f7e2f74439006/scripts/build-magisk.sh#L39-L118) 使用 Android ARM64 原生目标及独立 server、静态资源；[ci-magisk.yml:51–98](https://github.com/ojbkxc/RustSync/blob/9b8ebbed7d28c238cad5766b752f7e2f74439006/.github/workflows/ci-magisk.yml#L51-L98) 将构建及打包分阶段。可学跨平台单一 Rust 服务构建；禁止宽范围查找“第一个同名产物”作为目标 ABI、去掉版本小数点作为兼容/单调性证明、未审核复制可执行资源。参考项目的服务和管理 APK 不是本项目现成能力。
- TaskMod：官方 [v1.0.17 Release](https://github.com/ojbkxc/TaskMod/releases/tag/v1.0.17) 将 Root 服务、APK 管理入口、通知/磁贴、WebView 展示、Root 状态提示作为产品能力。只借鉴独立产品职责与界面切入点；Root shell、快捷系统操作、无条件前台常驻和重新启动不是本项目需要的权限或功能，本方案不复制和不接通。Root manager 与原 APK 的用户权限保持独立。

## 4. 现有项目的真实共享边界

1. **Go Android APK 保持。** `build.gradle.kts` 当前 `applicationId=com.lxseek.alpha`、`versionName=2.0.3`、`versionCode=200046`、`minSdk=21`、ABI arm64-v8a；现有 Go、Rust APK 共享包名/签名，是两种替代安装形态，不是两个可同时安装的应用。版本号与正式签发继续由原有流程控制。
2. **Rust Android APK 保持。** `core/src/rust/README.md`、`tools/{prepare,build}_meow_ffi.py` 固定 Android JNI/FFI 构建；该 FFI 是共享库、依赖 APK 内的 JNI 与 VpnService 生命周期。Rust APK 还存在 Go 导入辅助库，不能以库名断言纯 Rust。独立 Root module 不能拿这些 lib 当 daemon，也不能把 Linux GNU libc ARM64 二进制当 Android bionic 可执行文件。
3. **平台依赖留在宿主。** `RustEngineRuntime.kt:24–53,264–299` 使用 VpnService protect、真实 UID/package、重复 fd、JNI attach 及关闭；`service/.../TunService.kt`、`.../clash/module/TunModule.kt:47–73` 建立 Android VPN owner、真实 attach/stop；保持原 APK 的系统授权、Binder 和存储沙盒，不让 Root 模块擅自读取或启动 APK。Root 模块即使能看到 PID/端口，也不能把另外 APK 的服务当成自身，也不能借 Root 改其他应用的流量权限。
4. **共享控制目前是纯 domain。** `platform/rust-control/README.md`、`src/control.rs` 已定义 ReadStatus、Plan、可信本地 Approve、Apply、Verify、Undo 的类型/作用域、授权、TTL、幂等、准确状态等规则；没有实际 host、监听器、Web/API、持久化、TUN 或进程管理。不能用 HTTP 200、PID、配置哈希或合成测试冒充真实核心状态。Linux host 的独立候选与 Android module host 并行建设；其测试通过不证明 Android root 环境能力。
5. **Rust 唯一 Root 形态。** 建议原生 Android ARM64 standalone Rust daemon + 有限宿主层，与 APK 的 `MeowCore` 及 Linux SDK 无强耦合。复用经核验的 engine/config schema/validator、typed control 领域模型、合成 fixtures 和真实 readback DTO，不复制 JNI、Kotlin/Binder 或现有 Go runtime；暂时无法验证功能则返回 unsupported/unknown，不启动旧 Go 或产生假数据。数据单独按 module id、schema、owner/profile/generation 管理，既有 APK 数据不自动迁移。

## 5. 三层跨平台架构与响应式界面

以同一个 Rust 核心和状态模型维护多个产品，而不是各平台各做一份核心或界面：

| 层 | 职责 | 平台与响应适配 |
|---|---|---|
| 领域引擎/控制层 | 固定 Rust engine、配置模型、typed control、真实 mode/selector/status 等观测、明确 capability、权限、计划与回执。平台不支持的能力返回 unknown/unsupported。Go core 保留原 Android 产品；不混用数据或 runtime。 | 与屏幕、浏览器、JNI、系统路由及经理实现无关；纯模型可独立构建测试。 |
| 平台宿主层 | Android VpnService/Binder、Android Root module 独立 Manager adapter、Linux headless/desktop 宿主及未来 Windows/macOS 平台权限适配，负责认证、生命周期、文件/配置、native adapter、实际 readback。 | Root 模块不是 APK 新权限来源；Linux headless 不订制 GUI 运行环境；宿主真实能力与生命周期接入须分别验证，不能把桌面主机能力默认为手机可用。 |
| 表现层 | 现有 Android 原生 UI 保留，按照同一 DTO/capability/operation receipt 呈现真实状态。未来 Web/桌面使用同一套响应式页面组件与国际化资源，CLI为可选的本地管理入口；可按设备呈现不同密度，不复制一套业务状态和规则。 | Android 手机/平板竖屏、横屏、小窗/分屏、折叠状态；Windows/macOS/Linux 桌面或浏览器窗口按实际视口自适应；Linux headless WebUI 手机与 PC 浏览器同一响应式代码，无专用手机版后端或多份 WebUI。 |

设计以实际可用视口宽高和系统字体/安全区为准，不按手机型号或 UA 猜测布局，也不强制横竖屏。窄屏使用单列信息和精简导航，空间充足时可并排列表与详情；不因宽度切换改变选择、操作作用域、实际规则或回执。保持原 APK 的现有首页、代理双列/三列、订阅、分流行为和当前设计，不为了 Root 模块整体重写 APK、强制切换为 WebView 或加额外 Root 权限。跨平台共享的是协议、状态和组件设计；Android 原生 UI 和 Web 层不要求同一套渲染代码。

Linux headless Web 必须不运行额外桌面 UI，默认本机 loopback 与经验证的认证；需要从手机访问时，未来单独评审明确授权的远程管理、TLS、访问地址限制与权限，不因支持移动浏览器直接开放局域网/公网或暴露核心 secret。手机或桌面浏览器只是同一 API 的受限客户端。浏览器与原生 UI 都以共享真实状态显示能力，未完成 runtime 时明确提示不可用，不呈现假连接、假排行或假就绪。

验收：Android 320/360/393/412dp 竖屏、横屏及受系统小窗约束的可用宽高；大字体 1.0/1.3/1.5 倍、浅/深色、长节点和套餐、48dp 点击区域、IME/系统栏，切换与恢复不丢待处理操作/滚动焦点。Web/桌面测试 320、360、393、768、1024、1440 CSS px、受限高度、浏览器缩放200%、键盘/触屏/鼠标、长中文/英文、重排无横向无意义滚动、可达对话框、可聚焦与无数据状态；同一页面代码共享、同一 DTO 真实回执；响应布局不能绕过权限。没有对应设备或真实浏览器测试则明确待验，模拟布局图不是真机截图。

### 能力矩阵：通用功能、平台专属功能和实际菜单

参考 [Sparkle 平台方案](SPARKLE-PLATFORM-DESIGN-REVIEW.md) 与上文 Surfing 证据。矩阵为设计目标及适配优先级，**不是当前可用功能列表**。Go Android 保留已实现功能，不要求完全迁移到 Rust 的共享层；功能可用性来自当前实际宿主/引擎/配置/权限及其 readback，而不是 `android`、`desktop`、`magisk` 字符串或编译宏。无权限时可以在相关设置给出明确用户授权说明，未实现/unsupported 不展示可操作菜单，更不能静默降级。运行期间 capability 变化时取消失效操作并保持已保存配置，不用假进度、动态点击失败才暴露不支持。开发/关于页可显示只读的真实限制。

| 功能 | 两版 Android APK | Rust Android Magisk | Rust Linux headless / WebUI | Rust 桌面（Windows/macOS/Linux） |
|---|---|---|---|---|
| 导入与校验、配置/订阅 | 保持各内核已验证格式与账户绑定；禁止误称完全等价 | 建议复用实际纯配置校验、私有本地导入；未授权不复制 APK 账户/订阅数据 | 建议同 schema/validator、显式本地/授权来源；持久化适配待验 | 同 headless；本机文件选择和存储由应用宿主适配 |
| mode、节点/分组、网站/应用分流 | 保持已有真实能力；固定节点、地区选择仍需真实 capability | 共用纯控制模型及真实 adapter 后开放；Android Root 下 app UID/包身份与规则匹配必须实测 | 建议同一控制面；应用归属需 OS 实际证明 | 业务规则同 control；桌面 PID/进程路径与 Android UID 是不同证据，不能把 Sparkle 连接信息冒充每应用路由引擎 |
| 流量、连接、检测、日志与只读工具 | 只显示真实连接/状态，保持已有隐私边界；实际测试范围不同 | 建议真实服务/连接、运行日志和经过独立授权的主动检测；未证明全机覆盖 | 同一受限快照与分页，Web前端可复用 | 同一数据投影；本地通知、托盘和日志导出为宿主 UI |
| 配置校验、端口/服务状态、开机恢复 | 已有 Android VpnService/用户设置；不能绕过许可 | 独立 Manager lifecycle、显式 opt-in、禁用/卸载 cleanup，待真机 | systemd/发行版服务接入待验 | Windows SCM/macOS launchd/Linux desktop 的恢复与用户登录启动区分，各宿主验证 |
| Android VPN 权限、TUN fd、socket protect、包名范围 | APK 专属：由系统 VpnService 授权与真实生命周期负责 | 不使用 APK 的 JNI/VpnService 对象或假造 VPN print，Root 能力单独验证 | 不适用 | 不适用 |
| Magisk/KernelSU 版本、模块安装/升级/禁用/移除、Manager 状态 | 不适用；保留 APK 安装和系统签名更新 | Surfing 最有参考价值的独有入口；P0 仅验包和合成状态，后续真实服务状态与恢复，不能自动 Root 执行 | 不适用 | 不适用 |
| Root 下系统流量接管、热点和特定全局网络配置 | 不作为 APK 的额外权限 | Surfing 的独有系统能力；目前**不实施、不显示**，有明确授权后仍需独立最小权限与真机恢复审查 | 与 Android 的机制不同；需要独立授权和平台支持 | 与 Android 不同；需实际 OS 网络适配与授权，不能复用 Surfing 脚本 |
| 桌面标准系统代理、PAC、托盘、窗口缩小/恢复、快捷键 | 移动 UI/系统入口不同，不恢复已移除菜单 | Root 模块不是桌面应用，不适用 | headless 不承载窗口/托盘/快捷键；管理通过同一 Web/CLI | Sparkle 的独有设计价值；系统代理/PAC 是 OS 集成不是核心规则，按 Windows/macOS/Linux 实际 capability 呈现，托盘/快捷键经 OS 验证后显示 |
| 桌面 TUN、驱动/网络扩展权限、系统 DNS 恢复 | 由 VpnService 语义处理 | 不把桌面驱动当 Android 模块 | Linux TUN/系统 DNS 恢复独立验证 | 分别核验 Windows Wintun/SCM、macOS NetworkExtension/utun/签名、Linux TUN/路由及恢复；未验证隐藏入口 |
| Web 管理、CLI、未来 AI | 现有原生 UI，默认不新增服务端口或权限 | 独立本机受限接口；P0 未连接真实引擎不展示假控制 | headless 同一响应式 Web/CLI，默认本机 authenticated，仅明确授权后评审远程 | 可复用同一表现组件和 typed control API，桌面 renderer 不应直连 Root shell；AI 与普通 UI 共用真实授权/计划/批准/执行/核查契约 |

未来菜单返回 capability 时，至少包含 schema/实际 owner 与 profile/revision/generation、能力状态与稳定失败原因、安全操作范围和 pending/ready。功能的显示与是否可编辑/恢复须分开：已有历史设置在能力暂不可用时仍应保留，能否清理必须真实由宿主决定。联调矩阵检查切换引擎、订阅、权限、运行状态及视口时，旧 capability 失效、旧回执被拒、未实现入口不显示，桌面独有设置不误出现在 Android/Root 菜单，Root module 菜单不出现在 APK/普通桌面。仅在功能具备已验证能力时显示相应入口，优先现有可证实的功能。

## 6. P0 候选合并契约：三条边界分离

`ZIP 打包与验证器`、`独立 CLI/状态模型`、`平台生命周期与控制适配` 必须可分别编译/检查、失败互相不掩盖。路径名以各开发候选最终提交为准；本节是验收接口约束，不预先声明实现细节或合并结果。

| 边界 | 输入与输出 | 不得越界 |
|---|---|---|
| 打包与验包 | 固定源/提交、构建版本、安全的文件清单及 SHA-256、许可、平台/ABI、ELF 格式和明确依赖；输出可追溯候选 ZIP/摘要或拒绝原因 | 不调用 CLI 来伪造可执行程序、不运行安装脚本、无 Root 或签名密钥、无网络下载、不提交 tag。无真实 binary 时只能输出清楚标记的测试 fixture，不能名为最终可刷模块。 |
| CLI（独立进程） | 版本、配置验证、可信来源的真实状态等明确类型；未知/不支持单独错误，严格尺寸/路径/参数；仅用户明确选择的操作；后续启停必须有真实 owner 返回 | 不开放任意 shell、HTTP 管理口或 Root 命令入口；不能在验包阶段创建服务、系统路由或套用 APK 账户。未接入引擎时不能声称网络已就绪或把 synthetic status 当生产。 |
| 生命周期与平台控制 | 管理器真实安装、禁用、移除的生命周期 + 用户意图；单 owner（进程实例、generation）、实际真实 ready、有限失败、配置原子迁移及可核查资源恢复 | 不采取全局式 kill、无限重启、自动关闭其它 VPN、修改系统安全策略、自动提权、自动下载/执行远程配置。只读入口与写入操作的认证/权限分离，控制面不依赖 root 才能提供状态。 |
| Shared typed control | 与 core/host 真正连接后的只读/计划/确认/执行/验证；profile/revision/generation scope、真实 observation、明确 capability | 不从文件名或版本号猜运行中核心；不把 CLI 退出 0 当 effect 的可信回执；不绕过新的 action 的授权与状态验证。 |

P0 可以开发及合成测试包格式、拒绝条件、状态机、独立 CLI；**模块尚不允许安装启动实际服务、不写真实系统状态，直到 P1/P2 全部满足。** 若当前候选 CLI 是只提供 version/validate/status/unsupported 的骨架，应照实标注。验包工具及测试 fixture 不是未来生产 root ZIP、不是 native daemon，也不是系统授权通道。

## 7. 安装包、版本与发布契约

- 计划新增产物名固定为 `Android-Magisk-v2.0.3-arm64-v8a.zip`（通常式 `Android-Magisk-vX.Y.Z-arm64-v8a.zip`）。它与 `cmfa-v2.0.3-alpha-arm64-v8a.apk`、`cmfa-v2.0.3-rust-alpha-arm64-v8a.apk` 完全区分，前者为两种 Manager 可读的模块候选，不是 APK、第三个包名或 APK 更新途径。
- `module.prop` 应使用固定产品 module ID（不含版本）、严格版本值及单调数字 versionCode、有明确用途的描述，不与 APK applicationId 或参考模块 ID 冲突。初版如同源构建，可用 Android 现有 versionName=2.0.3/code=200046 进行标识，但之后模块有独立兼容策略；严禁将版本字符串去小数点后假作单调数值。P0 测试夹具版本绝非正式发布号的占用。
- 建议外部版本化 manifest（或等价严格可验证清单）记录 artifact type、module id、engine=rust、platform=android、ABI=arm64-v8a、实际支持的最低 Android/API 与 Manager（需验证后填写）、version/versionCode、固定 source commit、核心 pin/lock、control schema、所含文件及长度/摘要、许可；清单禁止包含凭据和不受限文件路径。字段真实由构建阶段取得，不能用“latest”或 UI 文本推断。
- 整包 SHA-256 sidecar 用于运输校验，清单签名用于包来源验证；摘要不等于签名、GitHub 提供的 digest 不等于独立签名、APK 签名不能证明 ZIP 可信。P0 无发布私钥，只测试签名清单形式、明确缺签拒正式安装。将来正式安装前须使用既有可信渠道独立验证发布签名与版本；包内脚本自称已验证并非建立信任，因为恶意脚本自己就可伪造结果。使用受保护的签发与审查流程，禁止下载即自动 Root 执行。
- 验包应拒绝重复条目、路径穿越、绝对路径、链接逃逸、未知可执行文件、超大或解包膨胀、非法权限、错误架构/ELF/loader、APK 或 Go helper 混入、缺失许可、manifest 字段冲突、未声明文件；仅在独立 staging 目录处理，不解压到实际 modules 目录。签名验证与 ZIP 结构验证可独立测试，不能仅依赖文件名。
- `.github/workflows/build-dual-core.yaml` 当前仅 manual、read-only 权限、产 ARM64 Go/Rust **unsigned** artifacts。`.github/workflows/build-release.yaml`、`tools/consolidate_release.sh` 当前稳定流程对唯一 v2.0.3 的 Go APK＋SHA256 **精确两资产**、原 release 元数据/old hash、tag/main lease、备份与恢复有硬约束。不能把第 3 种 ZIP 或 Rust APK 直接加到 dist 后沿用旧脚本，不能把所有资产 wildcard 当发布合同。P0 新工作流应独立、manual/contents:read、不含发布密钥和写 tag 权限、可验证 artifact 名及 SHA。后续多资产发布必须显式升级清单、备份/回滚全覆盖、保留旧版本链接，在用户授权及真实验收后单独实施。
- `app/.../ReleasePolicy.kt:45–60` 精确匹配同 engine 目标 APK 和对应 sha；`matchesEngine` 根据签名 manifest marker、原生库 inventory 判断 Go/Rust，旧 Go 限制在 legacy build≤200046。`UpdateChecker.kt:387–423` 验证 sha、archive 版本、签名、engine。保持现有 updater 不读模块资产、不装 ZIP、不自动跨核心升级；Rust 与 Go 即使同包名，也必须主动选择迁移，既存用户配置继续兼容。初版无 module 自动更新，不能让 APK updater 或远程控制自动 Root 安装。

### P0 构建证据封套（非安装包）

`tools/verify_magisk_build_evidence.py` 是与旧 API21 `verify_magisk_candidate.py`
合成形状测试分开的构建证据工具，不提供安装器。已有真实 standalone CLI 是 Android ARM64/API24
的应用级代理构建，不含 TUN、透明代理、系统路由及 Android 服务命令；API24 是该 CLI 的最低目标，
不能当成 Magisk/KernelSU 支持版本。旧合成形状即使通过，也不得直接装入 Manager。

- 计划正式名称仍保留为 `Android-Magisk-vX.Y.Z-arm64-v8a.zip`；当前证据只能命名
  `Android-Magisk-vX.Y.Z-arm64-v8a-build-only-<实际CLI源提交前12位>.zip`。
  外层固定三个成员：`README-BUILD-ONLY.txt`、`manifest.json`、
  `evidence/standalone-cli-artifact.zip`。没有顶层 `module.prop`、安装入口、脚本、服务或
  执行权限，内部原始 CI ZIP 保持逐字节一致，**只作为证据，禁止刷入**。
- 先从受信 GitHub CI 元数据读取 run/asset ID、完整 source commit 和外层 SHA-256，
  从该确切 source commit 的项目版本读取 versionName/versionCode；不要从待验证包自取这些期待值。
  工具再核对原始 ZIP 的 digest、成员安全路径和尺寸、CRC、严格 SHA 清单、source manifest
  的 Rust pin/lock/feature/no-TUN 边界及真实 ELF 结构/API24/PIE/Android linker64/ABI/依赖。
  元数据和二进制不执行、不解压到设备；外层采用确定性编码并逐字节复核，只允许规定的无执行权成员，
  拒绝额外条目、路径歧义、前后缀、重复清单、权限变更及不实能力标志。
  工具不认证签名来源，摘要不是签名，版本号由独立已核实的源码输入；没有 Root 或设备验收收据。
- 示例已核实的证据源是 [run 52567738740](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52567738740)，
  artifact 18164926126，实际源码 `adb29afdf832818378e2deb18bd32d2e0934db96`，
  2.0.3 / 200046，外层 SHA-256 `b6204c3ed5486eef460983817fbecf32cc2753d3174f615b3d6ddda5ec2b2957`；
  内部 meow 14,627,264 字节，SHA-256 `80bec57bb2a95de498a42e634c3241f0f01968fad0b4cec36e6dd997a0291a12`，
  ELF 只需 libc/libdl/libm；这不是当前 main 重新编译的正式模块。后续换核心 pin、API、锁或 features 必须审核并重新验证；
  不能把两端 APK 或其他模块的构建替作该证据。
- 正式安装前仍需在独立已获授权的 Magisk 与 KernelSU 真机逐项核对真实宿主版本、SELinux enforcing、
  bionic loader、模块/配置独立归属、安装/升级/禁用/移除、启动与关闭回执、冲突与资源恢复；
  任何后续网络范围扩展必须独立审批和验证。P0 不开启实际服务、无需 Root、不改系统状态、
  不影响现有 APK、签名及更新渠道；正式短名、发布签名及多资产发布流程保持未启用。

## 8. Manager 兼容与系统安全

依据官方 [Magisk 模块开发指南](https://github.com/topjohnwu/Magisk/blob/master/docs/guides.md) 及 [KernelSU 与 Magisk 模块差异](https://github.com/tiann/KernelSU/blob/main/website/docs/guide/difference-with-magisk.md)，二者均有 module 元数据及阶段性脚本，但安装场景、挂载体系与启动阶段不同；KernelSU 不能以 Recovery 安装作为兼容路径，并且系统目录挂载可能涉及 metamodule。不能因为 ZIP 同名就认定 Magisk、KernelSU 可同样运行。P0 不指定未经验证的最低 Manager 版本；预检应实际读取已授权环境的能力和版本，在未知 Root / Manager / Android 时明确拒绝。初版不需要系统文件 overlay、Zygisk、注入、隐藏或任何安全策略修改，不把 Root 可用性冒充授权。

- 安装：用户在可信 Manager 中主动选择，未授权/不是受支持环境/架构不符/版本倒退/完整性失败/空间不足/冲突未解决 → 保持旧有效配置与服务、不启动、不接管网络。安装流程离线、签名来源明确、不下载远端程序、不让订阅或管理端传入可执行脚本。初版只做模块自身私有数据和受限本机状态。
- 启停：期望运行与实际运行分离；只在确认有效配置、明确用户已启用、未手停、Manager 状态允许、意图与代次一致时恢复。状态机至少 NotInstalled / Unsupported / Stopped / Starting / Ready / Stopping / Failed / Unknown，另报 Disabled 或冲突；Ready 需要可信实际核心/配置/宿主就绪。崩溃有限次数退避且可恢复；不得因为无配置/授权而循环重启、持续探测或阻塞开机。进程操作仅针对已确证的自身实例。安装未完成、禁用/卸载、重载超时的旧回调不能变更新 owner 状态。
- 数据/控制：独立私有目录与受保护凭据，日志有界、稳定错误码、无密钥/账户/订阅内容/命中域名敏感历史。默认不读取原 APK 数据、共享存储敏感信息、Manager 外部配置。控制面采用本地 IPC、真实身份及最小权限；有角色分离，控制端默认非 root。未来 Web 同源、仅 loopback、独立高熵凭据、真正 Origin/Host/CSRF、幂等/限流及只读/写入确认。没有公开 LAN 端口或远程 root shell，未来 AI 只复用 typed control，不被赋予系统权限。
- 网络范围：P0/P1 完全无整机透明代理、热点、系统 DNS/IPv6 或路由修改，不接管系统网络，不默认拦截其他 APP。未来任何特定系统能力首先独立设计、明确用户授权并通过真实设备回收验收。若状态与其他 VPN/模块、现有系统网络或端口冲突，报告冲突并拒绝接管，不停止对方、不覆盖或隐藏。APK 禁用必须继续由原来的 VPN 生命周期实现，Root module 不调用 Android APK 私有接口。
- 升级与卸载：先验证准备候选、停止自身旧实例、确认事务边界、独立数据迁移及回滚；未恢复前保留 previous-good 和清晰状态。只允许删除程序实际拥有的文件及已核对资源，绝不按名称误删其他程序或改全局系统设置为固定“默认”值。若将来有获批的系统网络调整，必须原值 journal、完整所有权和比对当前值后恢复，出现其他 owner 更改则停止并提示。卸载默认保留配置，仅用户明确清除时删除该模块自己的数据；不能卸载/改签已安装 APK 或别的模块。

## 9. 实施顺序及质量门槛

| 阶段 | 内容 | 可验收结果 |
|---|---|---|
| P0：本轮 | 纯 packaging/manifest verifier、独立 CLI 领域骨架、生命周期/控制合成契约、本文架构与测试矩阵 | 只读构建/真正 host 测试记录、审查候选差异、拒错 fixtures，禁止真实 Root 安装或系统网络修改；无真实 daemon/交叉编译时标注。 |
| P1：原生 runtime | Rust standalone Android ARM64 实际 NDK/bionic 编译，固定 meow pin、依赖、最低 API 及 license；实际配置 validate、基于可信引擎的 status | 真实 Android-target ELF、依赖/ABI/版本/清单与宿主编译；仅显式应用级本机测试。缺验证不发布。 |
| P2：平台接入 | 用户主动 Manager 安装、独立自有文件与服务 owner、显式启停、有限开机恢复、冲突/禁用/移除/卸载、升级回滚 | 两种 Manager 独立真机或有权测试设备安装、运行时状态、重启与恢复才算通过；无系统网络接管。 |
| P3：操作体验 | 共用 authenticated typed control 的实际 readback、规则/节点可用能力、简洁本机 UI 或 CLI、隐私敏感错误反馈、无额外轮询 | 真实服务状态/控制回执与用户授权端到端；不能复用未经审核的 Surfing Web/control 协议。 |
| P4：发布评审 | 明确授权，签发 + 多资产白名单/完整备份回滚验证，保留原 Go/Rust APK 身份与自动更新 | 每个资产同一已声明来源、签名、摘要、实际验收报告及可恢复旧包；设备未验证的功能列为不支持，绝不因 P0 ZIP 生成就发正式版。 |

### 验收矩阵

| 测试组 | 无 Root/Host 可做 | 需要 Android ARM64 Root 真机 |
|---|---|---|
| 产物身份/来源 | 客户端两 APK 的 exact engine URL、签名/sha/ABI/version 负测；ZIP 不能被 APK 或跨引擎 updater 接受；清单版本、重复/未知条目、非法路径/链接、尺寸边界、损坏摘要/签名、错误 ELF/架构、许可与库依赖；同提交产物身份对账 | Manager 显示真实 module/version，可信安装/升级；真实 bionic/设备 loader、API、SELinux enforcing。 |
| 安装/启动/停止 | 合成 no-root、未知 Manager、不支持架构、空间不足、未授权、无有效配置、同端口/owner 冲突、超时、并发与重复调用；无假成功 | Magisk 与 KernelSU 各自测试；用户显式安装后 reboot/Ready；开机无配置、手工断开后 reboot 不恢复、权限撤销、禁用/移除、旧回执、崩溃后有限恢复；其他应用和模块不受影响。 |
| 升级/回滚/卸载 | 模拟前一有效版本、损坏包、配置迁移失败、进程替换过程退出、重复卸载、数据保留与明确清除；外部资源冲突拒恢复 | 已装旧模块→升级/失败回退，真实断电/重启、disable/remove/卸载及残留检查；核查 APK、其他模块、用户配置和正常网络未被改写。 |
| 配置/控制与隐私 | 严格 schema/恶意过大请求、凭据不入日志、失效 owner/profile/generation、重放/超时/并发、Unknown/Unsupported、独立 CLI 未连接真正引擎时不冒充 Ready | 本机 IPC/设备身份与真实读回，明确授权，未登录/无配置、同 profile/重载/换代；实际进程和私有数据权限。 |
| 网络与权限边界 | 静态/合成确认本期无系统透明接管、全局设置/hosts/SELinux 改写、自动执行脚本、额外权限、外网管理端口；不把 host fixtures 作为网络实测 | 本机应用级代理使用合法测试端点；IPv4/IPv6、网络切换、与系统 VPN/其他模块并存，停止/卸载后验证正常联网及状态；本轮没有任何全设备路由接管验收。 |
| 响应式视口与共用 UI | 共享 DTO/schema 与布局 fixture、Web 同一组件代码、不同宽高/字体/横竖逻辑、透传真实 capability，不影响旧 APK | Android 横竖屏/小窗/大字体，桌面真实窗口及 Linux headless 同一 WebUI 手机/PC 浏览器，触控/键盘、缩放、焦点、重排、主题；无设备标注未实测。 |
| 资源、体验与稳定性 | 静态分析、低频/有界任务、重复进程、空闲事件与队列上界、合成 UI 状态 | ARM64 真机冷启动、空闲/正常/大量连接、长期运行、CPU/RSS、FD/线程、电量、重启、弱网和实际 UI；不得用包体替代内存性能或用模拟图替代真机结果。 |

P0 参考审查完成，但包验收/CLI/生命周期/control 候选须独立记录真实编译测试与合并状态；本文不预填其他开发者的测试通过数。截至本次编写，未运行 Root 安装、系统路由、真机或 Magisk/KernelSU 装机验收。正式 Release、已有 APK tag 及用户设备均未修改。


### 版本与命名门槛

正式可刷候选完成同源、签名、真实 Manager 安装/明确授权启动/停止/重启/升级失败回滚/卸载验证后才使用 `Android-Magisk-v2.0.4.zip`，独立 SHA-256 校验。当前仅构建证据，禁止使用正式短名；`verify_magisk_build_evidence.py` CLI 额外从精确 Git 提交的 `build.gradle.kts` 核对唯一 versionName/versionCode，缺失/不匹配拒绝。仍需独立核对 CI run/artifact ID、digest 和真实设备验收，不能把旧 2.0.3 CLI 重贴成 v2.0.4。
