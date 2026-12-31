# 新架构研发与验收状态

记录时间：2026-12-31（UTC+08:00）。本页是研发证据索引，不是发布说明；具体构建以链接中的源提交、原生架构和实际产物为准。本页不代替 [设计哲学](DESIGN-PHILOSOPHY.md) 或 [接手规范](../AGENTS.md)。

## 核心设计

- 旧 Go/Mihomo 仍维护 Android ARM64 APK；新 Rust 核心向 Android、Linux（含无桌面服务）、Windows、macOS 等 64 位平台演进。普通连接、协议、规则、DNS、真实流量计数等热路径保持原生，不能为了插件化或减小包体牺牲基本能力。
- 新架构采用共享核心与类型明确的控制 API、独立平台适配、可复用响应式界面。静态数据扩展与低频执行扩展分开，WASM 独立选装，不与 Android 基础 APK 共同编译或默认后台驻留。
- 任何安装、授权、执行、真实引擎就绪及发布都是不同状态；按真实回执展示。AI 建议只进入原生 Plan 审阅，不绕过用户确认或实际配置 CAS。

## 已取得的可复核证据

| 方向 | 当前验收 | 证据 |
| --- | --- | --- |
| Android 基础包隔离 | 同源 Go、纯 Rust、Web CI 成功；两个实际 ARM64 APK 独立逐成员核验，未增加可选宿主或 WASM 载荷 | [Go](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52841804071) · [Rust](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52841804074) · [Web](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52841804164)；源 5f841b9 |
| 可选宿主依赖图和库 | Android target-resolved 基础依赖图通过；Linux amd64/arm64、Windows amd64/arm64、Intel Mac 原生库通过。macOS arm64 作业被取消，不能计入成功 | [隔离 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52843538504)；源 7ed04f3 |
| Linux 隔离执行与期限 | 非 root amd64/arm64 原生 worker Debug/Release 各 15 项通过，实际签名测试包、进程清理和原绝对审批期限验证通过 | [内核 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52845529792)；源 3c944b3 |
| Rust WASM 样本 | amd64/arm64 独立编译产生完全相同的 6,412 字节 guest；10 个实际签名隔离样本最高 812,797 / 1,000,000 fuel。双架构 Manager/CLI Debug/Release 各 28 项、默认管理命令隔离、严格依赖图及无签名材料 6 项均通过 | [完整执行 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52848338262)；源 ea38008 |
| 独立 Linux 安装包 | 同源 amd64/arm64 三包候选真实非 root 安装，各 9/9 安装后签名测试、真实 TTY 授权、worker 执行、结果回读及归档复验。实际产物独立验核 | [安装包 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52849972905)；源 96714f8 |
| Linux 本地 Web 网关 | amd64/arm64 原生 default Debug/Release 各22，gateway 各27，共196项；AMD64 实际 Chromium/Playwright 通过。ARM64 浏览器未测试；仅授权合成插件清单，不是生产 core 管理认证 | [Web 网关 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52852032313)；源 6d3490e |
| Linux 真实内核控制实验 | AMD64 与 ARM64 非 root 官方 Meow v0.34.1 分别完成真实启停、认证读回及异常拒绝2/2；ARM64 另有否定跨架构和旧 pin 测试1/1。双架构严格目标依赖图一致。仅控制验证（AwaitingReady），不代表代理、TUN 或数据面可用 | [AMD64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52853402240) 源 18c3a8f · [ARM64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52854865170) 源 c9f98d4；[控制设计](../platform/rust-host/CONTROL-FIXTURE.md) |
| 同源真实控制状态与 IPC | AMD64/ARM64 每架构官方控制观察3项、IPC all-feature35项（含6 named pathname），再明确执行此前忽略的官方原生 IPC/Node 状态投影1项，共78项实际通过。旧授权撤销、期限、单次消费、Starting 非 Ready、持久记录不变、停止清理证据均通过 | [AMD64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52857109438) · [ARM64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52857160530)；同源 2c109c1 |
| Linux 锁定源码内存数据路径 | 实际 pinned Meow 源库直链；内存流真实上下行计数、relay、半关闭、拒绝与清理通过。没有创建网络套接字；不是官方二进制、真实 VPN 数据面、吞吐或性能测试 | [内存试验](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52863031984)；源 faa65444 |
| Linux 独立 ControlOnly CLI | AMD64/ARM64 各3项单元测试及4项真实 PTY 验收通过：无终端、真实 PTY 拒绝输入、错误 pin 及输入精确批准挑战后的官方引擎控制读回和精确停止（合成验收）。默认关闭，无 Ready、VPN、服务安装或正式发布 | [AMD64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52863125375) · [ARM64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52863242769)；同源 faa65444 |
| 共享启动与安装状态 | 真实普通用户 systemd 离线 parser 验证通过，没有注册或启动服务；安装迁移的真实 pinned-loader 与其余合同回归均通过。安装持久化不代表运行态已应用 | [启动描述](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52857049777) · [配置迁移](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52857049832) · [Go 回归](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52857049649)；源 2c109c1 |
| Linux 本机只读状态 HTTP 网关与 WebUI 端口 | `rust-local-ipc` 默认关闭特性 `local-web-status`（零新依赖，127.0.0.1:0 单次连接、强头/同源/恒时鉴权与 `LocalReadGrant` 自动退役）全特性 Debug/Release 与 `39 passed; 0 failed; 2 ignored`（`ipc-all` 摘要 `54b9eb02...`）通过；原生官方 Meow v0.34.1 `actual_control_fixture_web_status_once` 在 AMD64 与 ARM64 双架构通过；AMD64 真实 Chromium 151.0.7922.34 `local_web_status_browser_fixture` 直通 `StatusLocalHostPort`（`OFFLINE -> 已停止 -> 重放拒绝 -> 退役`）通过。ARM64 浏览器未测试；生产页面保持离线，无默认监听与实机控制 | [IPC CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52937686250) · [WebUI CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52907290494) · [AMD64 Meow+Chromium](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52937685792)（342d3c1）· [ARM64 Meow](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52936453944)（d4077d4） |
| 主页单行出口 IP、流量排行、Rust APK 去重与 `v2.0.4` 刷新（历史） | 同源 `5acbc7c` 刷新公开 `v2.0.4`：Go `26,147,195 B`（`9ae0064e...`）、纯 Rust `25,967,069 B`（`01812b86...`，少 `180,126 B` / `-0.69%`）。旧 `202d25e` 资产备份至 `18319853013` | [Go](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52938818265) · [Rust](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52938816815) · [签名](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52940698172) · [刷新](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52940864183)；源 5acbc7c |
| Android `v2.0.4` 再次刷新（订阅兼容 + 排行/设置重构） | 同源 `212081d`（保留 `bb4dece` / `46485d9`）：标准 Clash 静态选项与加密 DNS 兼容（运行态忽略桌面控制/监听，`GEOIP` 仍待 `Country.mmdb`，`PROCESS-NAME` 继续拒绝）、离线 `geosite.dat` 暂存、首页有限安全原因与隐藏 Go 专用恢复按钮、流量排行与设置页卡片重构 + 8 语摘要。未签名 ARM64 APK：Go `26,071,084 B` vs 纯 Rust `25,907,794 B`；公开签名 `v2.0.4`（`200049`）：Go `26,155,555 B`（`a552c27aef62...`）、纯 Rust `25,991,813 B`（`952288719836...`，少 `163,742 B` / `-0.63%`）。独立公网下载 `sha256sum -c` 均通过；刷新前备份 artifact `18336350342`，`v2.0.3` 未动。`publish` 作业末尾因 GitHub CDN 短暂缓存触发非快进回滚 403 而标红。未做 Android 真机验证 | [Profile CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52977132957) · [Go](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52977132996) · [Rust](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52977133021) · [签名](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52979261338) · [刷新](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52979494211) · [Release](https://github.com/ojbkxc/ClashMetaForAndroid/releases/tag/v2.0.4)；源 212081d |
| 多平台 Rust 核心/CLI 预览 (`desktop-v2.0.4`) | 隔离预发布（非 `Latest`），固定上游 `meow-rs` `v0.34.1`（`5ace539`）。6/6 目标平台构建 + `publish` 全部成功：Linux AMD64 (`11,259,334 B`, `e6417c5b...`)、Linux ARM64 (`10,789,919 B`, `4f592858...`)、Windows AMD64 (`.exe` `20,949,504 B`, `3b168213...`；`.zip` `10,560,026 B`, `f8b86b43...`)、Windows ARM64 (`.exe` `18,600,960 B`, `9243cc7f...`；`.zip` `9,552,412 B`, `80d20acf...`)、macOS AMD64 (`9,783,096 B`, `692e789a...`)、macOS ARM64 (`9,042,336 B`, `9031fab7...`)。Linux AMD64/ARM64、Windows AMD64、macOS AMD64 执行原生冒烟测试（`-v`/`--version`/`-t`），Windows ARM64 与 macOS ARM64 为交叉编译未实机运行；17 件公开资产独立下载并通过 `SHA256SUMS.txt` 与全部 sidecar 校验。无 GUI 安装器、无 OS 代码签名/公证、未做桌面真机 TUN 验收 | [CI 7/7](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52983885774) · [Release](https://github.com/ojbkxc/ClashMetaForAndroid/releases/tag/desktop-v2.0.4)；源 3fb25ad |
| macOS 私有持久化原语 | Intel Mac 原生 Debug/Release 各 7 项通过（APFS 原语、ACL、锁、无覆盖、交换、完整同步及读回）。ARM64 交叉检查通过，但原生 CI 取消 | [macOS CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52845629220)；源 3c944b3 |
| Windows 私有持久化原语 | 两架构交叉检查及托管机器原生编译成功；普通用户 gate 拒绝 elevated runner，linked token 不存在、restricted CreateProcess 返回 access denied。不降低生产检查，不宣称存储已支持 | [初次 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52847069932) · [低权限 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52850041869) |

### 实际同源 Linux 候选安装包体积（原始 tar，非压缩下载 ZIP）

| 候选工具包 | AMD64 | ARM64 |
| --- | ---: | ---: |
| 仅管理 host | 3,082,240 B | 2,877,440 B |
| 离线人工执行 rank-host | 3,317,760 B | 3,072,000 B |
| 独立离线 publisher | 686,080 B | 634,880 B |

这些是可选工具包，不是 Linux VPN/代理应用，也不是 Android APK。三个归档均不含测试密钥、测试 guest、测试可执行文件或用户配置；不同 host 使用相同签名校验后的 worker。真实旧版本升级未测试，原生代理流量、生产信任登记和发行签名均未验收。正式发布须独立授权的发布者密钥与可信工件来源；现有公开测试密钥永远不能作为正式信任根。

## 已实现的可复用模块

- [公共 ABI](../platform/rust-plugin-contract/README.md)、[签名、持久化与离线发行工具](../platform/rust-plugin-package/README.md)、[受限运行时](../platform/rust-plugin-runtime/README.md)、[独立 worker](../platform/rust-plugin-execution/README.md)、[排行 guest](../platform/rust-plugin-rank-guest/README.md)、[纯内存无签名材料准备](../platform/rust-plugin-release-prep/README.md)。
- [Linux 管理器](../platform/rust-plugin-manager/README.md)、[单次授权执行](../platform/rust-plugin-manager/RANK-EXECUTION.md)、[显式人工离线 rank-once](../platform/rust-plugin-manager/RANK-CLI.md)、[独立安装包](OPTIONAL-LINUX-PLUGIN-HOST-BUNDLE.md)、[安装后测试](TEST-INSTALLED-RANK-HOST.md)。普通管理工具默认不具备执行权限。
- [可选扩展跨端呈现](OPTIONAL-PLUGIN-PRESENTATION-ADAPTER.md)、[真实本地管理回执桥](OPTIONAL-PLUGIN-LOCAL-PRESENTATION-BRIDGE.md)、[Linux 只读 IPC](../platform/rust-plugin-local-ipc/README.md)。服务端 pathname 已在 Linux 两架构原生验证。客户端及生产页面认证、实时撤销接线仍需对应原生验收；页面缺失真实宿主时隐藏入口。新增只读共享能力投影候选复用现有授权与状态版本、期限，实验性控制验证不会提升为 Ready 或操作权限；现有 Web wire 不变。
- [AIGX 可选连接器](../platform/rust-aigx-connector/README.md)、[本机 TLS](../platform/rust-aigx-https/README.md)、[目的地安全策略](../platform/rust-aigx-https/PRODUCTION-ADMISSION.md)、[虚构凭据授权测试](../platform/rust-aigx-https/VAULT-FIXTURE.md)。仅真实本机 TLS 与合成数据；真实网关、平台密钥库和公网生产连接保持未启用。原生本地建议审阅接口仅生成待确认的 Plan。
- [macOS](../platform/rust-macos-store-probe/README.md) 与 [Windows](../platform/rust-windows-store-probe/README.md) 私有存储原语探针，不是生产存储，不能宣称具备完整崩溃恢复或抗恶意同 UID 并发属性。

## 下一阶段验收顺序

1. Linux 内核控制面：AMD64 与 ARM64 固定合成配置的原生启停和认证读回已分别验收。同 owner 的短时只读状态到现有本地 IPC 与现有 Web 模型的同源双架构端到端测试已通过，仍保留 Starting。下一步为运行资源证明与受控生命周期；真实 AMD64 Chromium 151 原生授权 IPC→DOM 渲染、三种宽度/深色、撤销及清理已通过 [复验 CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52860161282)（a4f40bb；首次版本预检失败保留 [记录](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52859050294)）；ARM64 浏览器未测试，生产认证/管理入口仍未启用。无网络套接字的 [锁定源码内存转发试验](../tools/fixtures/rust-data-plane-memory/README.md) 首次 upstream Release 源库构建成功，但 Rust fixture 直链因 Cargo 1.100.1 新产物路径 E0463 失败（[CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52860236481)）。修复以实际本次 compiler-artifact 与 native linked paths 为准并以真实合成链接正反例验证；第二次 [CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52861716925) 源库及链接回归成功，但实际 BoringSSL 声明的缺失可选 native 搜索目录触发门禁；只允许省略该真实构建单元私有输出目录内的缺失可选目录，保留缺失编译产物/越界/符号链接拒绝。第三次 [CI](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52863031984)（faa65444）实际锁定 Meow 源码直链，合成内存流上下行计数、relay、半关闭、规则拒绝和清理均通过，未创建网络套接字；只证明测试覆盖的源码内存数据路径，不等于官方二进制代理、VPN 或性能。另有独立 [手动 ControlOnly CLI](../platform/rust-host/CONTROL-FIXTURE.md) 候选，默认关闭、普通用户实际终端单次确认、固定实验配置，不安装服务或长期驻留；同源 faa65444 的 [AMD64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52863125375) 和 [ARM64](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52863242769) 每架构3项单元测试及4项真实 PTY 验收通过，包括真实官方引擎控制读回、精确停止、无终端/拒绝/错误 pin 不写工作区；仍是 ControlOnly，不产生 Ready、VPN 数据面、系统服务安装或正式发布。不同构建的 SHA 不可混称或静默改 pin；进程存在不代表 VPN 或数据面可用。普通 Meow REST 写入不提供原子条件更新保证，生产写入须证明单一写入者或引擎原生代际 CAS，并进行真实同范围结算。
2. 真实 Linux 本机管理页面：已在 `platform/rust-local-ipc` 增加默认关闭、零新依赖的 `local-web-status` 单次环回只读 HTTP 状态网关候选（复算同一 `BrokerScope` 围栏、`build_status_projection`、`decode_local_status` 复验及 `LocalReadGrant` 自动退役，仅允许 `127.0.0.1:0` 上最多一次中性 `GET /` 与一次强校验 `POST /v1/status`），并在 `platform/web-ui/status-local-port.mjs` 增加无 `fetch`/无存储的 `StatusLocalHostPort` 会话适配器（包装 `ProjectionSessionFence`，异常即关闭回退 `OFFLINE` 并退役会话；生产 `main.mjs`/`index.html` 保持严格离线）。后续仍需可信原生启动器、真实运行面接线及逐项原生用户授权操作验收；无默认公网/LAN 监听、无浏览器直接审批。
3. 独立插件发布与升级：正式独立发布者授权、可信来源/可复现构建材料、真实旧包独立 slot 和业务状态迁移、实际发布签名、撤销与回滚。未验证不得将实验 Actions 归档当作正式 Release。
4. 其他平台：可用的 macOS ARM64 原生 runner、真正普通 Windows 用户环境；随后独立生产存储/生命周期、平台 API、安全适配、横竖屏及 Web。Android 真机、网络和资源消耗必须以真实测试衡量；iOS/HarmonyOS 等不得仅凭共享源码承诺支持。

更新此页时分别记录实际编译、实际设备/原生行为、同源完整产物与正式发布。实验中断、runner 不可用与失败都要保留实际结论，不得降级通过或借版本号推断证据。
