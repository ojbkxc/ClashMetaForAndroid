# Rust Android APK 体积优化路线（实验结果与默认构建候选，未发布）

> **2026-12-31 实物更新（v2.0.3/200048）**：本页较早混合包数字和四阶段迁移为历史基线；当前已公开签名纯 Rust 手动试用包为 25,860,573 B，Go 正式包 26,055,951 B，纯 Rust 无 Go 辅助库。实际 ZIP：Meow 15,257,092 B（59.00%）、离线 Geo 5,566,473 B（21.52%）、DEX 1,665,254 B、资源表 1,483,564 B、res 1,636,873 B，其余签名/文件/开销 251,317 B。减半目标 12,930,286 B 已低于单一内核；若其余功能数据保持现有大小，原生库须缩至 2,326,805 B（-84.75%），没有依据保证。既有同源无损 Geo A/B 节省 1,120,266 B，尚未切换默认、未验真机首次解压和升级。下一步同一纯 Rust full feature/锁/NDK/Geo 的单变量 `thin-lto-strip` vs `thin-lto-strip-s` 试验仅用于构建测量；不删除协议、Geo、诊断能力或改变签名/正式更新。

## 结论与证据边界

- 本文基于 c3a438b 初审，复核宿主 main `5e614f4a5e40413d0a29dc0cc5b6567a9a5c7500`，Mihomo gitlink `d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0`、meow-android FFI `e182554db37682b81204f56c4960fec6e677ef6e`、其 Cargo.lock 锁定 meow-rs v0.34.1 `5ace53975cb654b8d26b7359bbe7390cb2c7ef61`。后续合入 Rust 本地分流、连接详情等改动应重新跑门槛。
- `docs/RUST-PLATFORM-BOUNDARY.md` 所记 Go 24.58 MiB / Rust 41.80 MiB 是此前未签名 ARM64 测试包。更新的已完成双版 CI [c3a438b](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52553538148) 实测 Go 25,875,863 bytes（24.68 MiB）、Rust 43,937,240 bytes（41.90 MiB），均为未签名 ARM64 验收 APK。其 Go 辅助库压缩后 15,416,653 bytes；更新的同提交双版 CI [d53c8dc](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52561154381) 均成功：Go 25,952,408 bytes（24.75 MiB），Rust 44,017,673 bytes（41.98 MiB），未签名 ARM64。libclash.so 两包压缩15,445,750 B/原45,452,040 B，Rust libmeow_android_ffi.so压缩18,061,054 B/原42,734,992 B。原始 .so、APK ZIP 内压缩字节、实际安装占用与 PSS/RSS 是不同指标；此为真实基线，不是本 A/B 结果。
- [40acbce 严格 A/B](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52581199693) 的两个构建及 compare 全部成功；相同 SHA、Cargo/Mihomo、四个 Go 输入哈希、ABI/NDK 和工具链，完整原 features：APK 44,090,177 B → 41,075,721 B（-3,014,456 B / -6.84%），Meow 原始/merged 62,393,856 B → 33,878,824 B（-45.70%），AGP stripped 42,734,992 B → 33,878,816 B（-20.72%），APK ZIP 压缩 18,060,981 B → 15,046,524 B（-16.69%）。两个实际 APK 含959个非目录成员，其中958个的解压SHA/压缩和未压缩大小完全一致，仅 Meow ELF 变化，JNI/DEX/ABI 门通过。此为未签名构建证据，不是设备性能、运行时内存或网络性能结论。
- Rust 不是 Go 的流量后备：`Bridge.init` 在 Rust 构建只调用 `nativeInitImportOnly`。Rust 使用 Meow 的真实启动、TUN、控制器、流量、测速及状态；不启动 Mihomo 来填补 Rust 不支持的功能。但两份 APK 现在都打包整套 Go helper 的 ABI，Rust 还额外包含 Meow FFI。直接删 Go helper 将破坏实际在用的订阅功能。

## 为什么包大：真实调用链

| 当前职责 | c3a438b 实际入口 | 可以替换的最小边界 / 必要约束 |
|---|---|---|
| Android 构建与链接 | `core/build.gradle.kts` 两种 engine 皆编译 `cfa/native` → `libclash.so`，相同 Go tags（含 CMFA / gVisor）；`core/src/main/cpp/CMakeLists.txt` 的 `libbridge.so` 强链接 clash；Rust 另加 `generated/meow/jniLibs/arm64-v8a/libmeow_android_ffi.so` 和 MIT NOTICE | 首先拆开 Rust import-only 构建图和 Go 数据面，不能只删 APK 成员或依靠 Kotlin 分支期望链接器去掉所有 runtime |
| 账户 / 订阅加载 | V2Board/手动URL/文件/二维码 → ProfileManager → ProfileProcessor.validate → Clash.fetchAndValid → JNI `fetchAndValid` → `config/fetch.go` | 保留现有账号 issuer+账户+UUID+source SHA、活体 generation lease、取消/文件 Room 原子提交。Rust downloader 用普通 OS socket，不进 Mihomo；保留 HTTPS 同源、TLS、状态码/头、FD及错误归类 |
| 订阅识别与转换 | `normalizePrimarySubscription` / `normalizeSubscriptionBytes`、`nativeProfile` 使用 Mihomo RawConfig、`convert.ConvertsV2Ray`，以及 `subscription_foreign.go`、`subscription_text.go`、`subscription_credentials.go`、`subscription_ws_identity.go` | 保留 native Clash YAML/JSON 原字节、plain/base64 URI、外部 JSON/text 的有损拒绝、稳定名称和生成 UA；识别成功不等于 Rust runtime 支持该协议 |
| Rust 启动前权限边界 | `RustProfile.read → Bridge.nativeRustProfileCheck → rust_preview.go`：8 MiB/4096 有界严格 YAML、拒绝不被 Android 等效实现的字段/规则/凭据，复制私有运行文档并强制 strict、禁 logbook/ledger/notes，然后 `RustEngineRuntime.validate → MeowCore.nativeValidateConfig`；启动再使用 Meow 实际配置 | 可移植的 Rust AST/IR + 版本化严格校验；必须保留语义等价检查和 Meow 校验，原订阅不变，禁止把运行时生成文档写回来源 |
| 本地网站/应用分流 composer | c3a438b 的 `rust_local_policy.go` 是离线候选；后续 main 47b9a9e 已合入受控候选（生产门禁仍关闭） `nativePrepareRustLocalPolicyBytes → rust_local_policy_candidate/wire.go → RustPurposeReadback` | 已合入代码，启用后计入有效依赖。保留 deterministic YAML 类型/映射顺序 fingerprint、凭据变化、目标真实组能力、可信 Android 单应用 UID/签名、订阅优先于本地补充、完整原生 `/rules` 回执；原始第三方 PROCESS/AND 继续按现有边界拒绝 |
| 单节点分享 | `RustNodeShares` 实际 Meow `/proxies` 验证组/叶子 + 私有文件/运行文档 SHA + 短期一次性确认，再 `nativeQuery/ExportRustNodeShare → rust_node_share.go → node_share.go` | 目前 Rust 仅可无损表示的 HY2/AnyTLS 受控 File-profile 分享；VLESS 尚无等效明确 xudp 分享，不假支持。不扩大为订阅凭据导出，保留过期/代际/原文件/节点 digest 校验、URI/QR 长度及确认 |
| 模式及覆写持久化 | `Clash.query/patch/clearOverride → Bridge.nativeRead/Write/ClearOverride → override.go`；`RustProfile.mode` 检查 `filesDir/clash/override.json` 与 Go session slot，拒绝覆盖含高级旧字段的配置 | Kotlin service 层原子覆写文件和会话状态可先替换，兼容原路径/语义、拒绝静默覆盖其他键；不修改 Go 正式版 |
| 诊断/流量/节点 | RustControl HTTP（数值 loopback + 独立随机 secret）、RustEngineRuntime、MeowCore 已承担 Rust 数据面；不支持的 Go 直测、原生日志/诊断缓存清理等明确不可用 | 不移除宿主诊断和实际连接状态、不开启历史账本，不从 Go 填 Rust；Rust 本地控制器认证、所有权/FD/启动回执和日志隐私补丁保持 |

### 现有导入与运行能力不可混淆

Go 转换可识别 Clash、FlClash 给出的兼容订阅、plain/base64 URI 中 SS/SSR/VMess/VLESS/Trojan/HY1/HY2/AnyTLS/TUIC，以及明确可等效的 sing-box、Xray/V2Ray、SIP008/Outline、Surge、Quantumult X、Loon 等节点导出。它不是对原始外部脚本/DNS/复杂规则的无条件转换。Rust 现有严格 gate 只准静态受限 HTTP、SOCKS5、HY2、AnyTLS、TCP VLESS，静态 select/url-test/fallback、域名规则、最终 MATCH；复杂 providers、脚本、未等效参数/规则必须明确失败，上一份有效订阅不能丢。

meow-rs 固定版本 `crates/meow-config/src/provider_payload.rs` 确有 share link parser，但它会跳过坏行、重复 query 覆盖、使用 lossy UTF-8 percent decode，未覆盖 SSR/HY1 和我们的 foreign converter，不能直接替换我们整批严格拒绝、凭据及稳定 WS identity 的实现。应逐项补齐严格语义后做差分测试，而不是把「已解析」当「无损连接」。HY2/VLESS REALITY/AnyTLS 是必须保留与实际验收的协议。

## 原生编译可独立试验，不先删除协议

- 固定 FFI 的 `Cargo.toml` 为 standalone cdylib，显式 full 级协议/传输/features（包含 VLESS Vision/REALITY、HY2、AnyTLS；其他常用协议和未来能力亦保留）。其没有 `[profile.release]`；meow-rs workspace 的 `lto=true,strip=true,codegen-units=1` 不会自动传播给提取的独立 FFI crate。`tools/build_meow_ffi.py` 在提取后目录调用 `cargo build --lib --locked --release --target aarch64-linux-android` 且由明确的 release-profile 映射设置 Cargo 构建环境，保持已有补丁、依赖 pin、NDK linker/16 KiB。所有 ambient CARGO_PROFILE_RELEASE_* 均不作为未记录输入；不同 profile 分别使用独立 Cargo target 与 Gradle task input。
- 已用同一 Cargo 1.100.1 在独立无依赖 host cdylib 小样本确认：默认 rustc 参数含 `-C opt-level=3 -C embed-bitcode=no -C strip=debuginfo`；设置 `CARGO_PROFILE_RELEASE_LTO=thin`、`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`、`CARGO_PROFILE_RELEASE_STRIP=symbols` 后确实传入 `-C lto=thin -C codegen-units=1 -C strip=symbols`，并保留测试动态函数导出。此证据只验证 Cargo 选项，不是 Android 包体或 FFI 性能测试。
- AGP 固定 8.8.0。根 `build.gradle.kts` packaging 只排除 DebugProbesKt.bin；release 有 R8/资源 shrink，但无显式 `jniLibs.keepDebugSymbols` / `doNotStrip` / `useLegacyPackaging`；Rust 生成库进入正常 jniLibs 路径。预计 merge/strip task 名为 `mergeAlphaReleaseNativeLibs` / `stripAlphaReleaseDebugSymbols`；具体 intermediates 与是否已 strip 必须用实际 CI 产物核实，不能把未 strip .so 的下降视作 APK 降幅。
- **不能直接切上游 minimal**：固定 meow-app 的 minimal 包含 ss/ss-obfs/trojan/DNS/listener-mixed，不包含本项目必须的 HY2、VLESS 和 AnyTLS。预览 gate 暂不启用某个功能也不是删除本项目未来兼容能力的授权。保留完整 feature 图、Cargo.lock、NDK、签名身份、包名和版本。

完整 FFI ARM64 A/B 已在上述 40acbce 完成，未以 headless host 体积替代 APK。默认切换候选只复用已实测的 thin LTO / 1 codegen unit / strip symbols，合入后仍需 exact-main 双 APK 验收。本候选未签名或发布，不宣称已经通过真机。

## 四个可逆阶段

1. **测量与独立编译优化。** 同 SHA、相同 ABI/NDK/lock/fullfeatures 做未签名 default release vs thin LTO + codegen units=1 + strip symbols；优化等级 s/z、fat LTO 等另作单变量实验。本候选依据 40acbce 实测结果将 Rust APK 默认切换至 thin-lto-strip，不影响 Go。记录 raw .so、AGP merged/stripped、最终 APK 真实字节、ELF 结构和 JNI。新实验 workflow 仅手动触发。
2. **Go helper-only 构建边界。** 拆独立静态 conversion/probe/helper Go package 与专用 JNI，不注册、启动或依赖 Go data plane。现 config 包混合纯转换与 runtime，尤其 `nativeProfile → MC.UnmarshalRawConfig`、MC 类型签名、node-share 的 shared runtime helper、purpose catalog/fingerprint 必须解耦。优先保留已验证的原转换器，逐项差分测试替代 native 检测；如果不能等效，宁愿暂保留依赖。此步仍可包含小型 Go helper，不虚称已纯 Rust。Go 正式版不动。
3. **替换静态职责。** 先 service 自有 mode override（相同文件与旧设置保护），再 portable Rust AST/IR + strict validator、local website/app composer、static share encoder。保留 Go 历史 fingerprint 规则：typed scalar tag/value、序列顺序、映射顺序无关、凭据变化、SHA-256 和 Go canonical JSON/转义的字节级语义；若要换算法须版本化并仅对确实等价映射迁移，不批量失效已有分流。HTTP/FD transport 移到宿主/portable adapter，保留同源 HTTPS、凭据/UA、响应边界、staging 与原子提交。
4. **逐格式迁移并删除旧辅助。** 逐一补齐 URI、foreign JSON/text、旧 config/WS UA 等；对同一份已经获取的原字节 shadow 旧、新实现（不重复请求、不泄露真实订阅、使用合成 fixture 比较完整结果/错误）。Meow 真正校验和规则读回是最终许可。仅当 Rust helper 调用为零且矩阵验收通过，移除 Rust APK 的 libclash/libbridge（及仅用于 Go 的 DEX/JNI），对应更新按 engine 区分的 APK/ELF/DEX gate；Go APK 保留原库和能力。禁止把 Go 辅助当 Rust 网络回退机制。

## 验收矩阵

| 验收面 | 必测输入/行为 |
|---|---|
| 源与格式 | 原生 Clash/Mihomo JSON/YAML/base64 原 authored bytes；plain/base64 URI SS/SSR/VMess/VLESS/Trojan/HY1/HY2/AnyTLS/TUIC；sing-box、Xray/V2Ray、SIP008/Outline、Surge/QX/Loon 实际当前受限语义。重复/锚点/多文档/未知选项按原边界拒绝，不能删规则或组冒充兼容。 |
| 协议和凭据 | HY2 密码/SNI/ALPN/带宽/端口参数，REALITY public key/short-id/TLS/SNI/network/flow，AnyTLS 密码/UDP/ALPN/idle 参数。缺字段、坏 UTF-8、特殊字符、重复冲突、未知设置不得降级。生成 WS UA 连续刷新10次稳定，真实 server/auth/transport 改变要准确失效。 |
| 下载与事务 | HTTPS 同源/跨域拒绝、认证失败、TLS、204/205/206、超时、取消、8 MiB/4096 及更大原配置的现有明确边界、下载失败保留上一份有效 profile、HEAD 元信息 fallback、重复 header 冲突、跨进程 account generation/CAS/临时文件及数据库回滚。 |
| 账户/订阅 | V2Board 原登录安全桥、旧密封凭据升级、issuer/account/source 摘要、同来源/手工编辑/退出竞态、无订阅/已授权但配置失败区分、套餐/流量真实值、导入与账户绑定不改。 |
| 分流/分享 | 旧配置及 fingerprint 兼容；原规则优先、网站/应用验证隔离、未知 UID/shared UID/卸载签名变化拒绝、真实 /rules 与启动回执、恢复默认。静态分享的原 profile/row digest、组/叶子、一次性60秒确认、二维码渲染及敏感数据保护，VLESS 暂不支持的分享不得虚报。 |
| 系统/联网 | 两版同一签名身份和升级（实验包本身不用于覆盖正式包），ARM64/16 KiB/JNI，VPN 权限/TUN/IPv6/DNS/切网/停止重启/失败清理，HY2/VLESS REALITY/AnyTLS 授权自有测试端点，各版真实支持的6路测速（暂不支持的能力明确显示）、活跃连接/排行与诊断，不启动 Go fallback。 |
| 规模和性能 | 20/500/4096 节点和连接，上下行/耗时/CPU、长期 PSS/RSS、FD/线程、p95 启动时间与授权测试端点吞吐。相同设备/网络/配置至少5次；建议实验比较门槛为 p95 启动不恶化超过10%、吞吐不下降超过5%（仅建议，非已承诺 SLA），功能、安全和隐私必须零回退。 |

既有 `core/src/main/golang/native/config` 的 rust_preview、rust_local_policy、rust_node_share、subscription_import/foreign/transport/credentials/ws_identity/download/reality_validation 等约40个 Test 函数，连同 Android JVM、Rust pin/ELF/owner 等合成 fixtures，作为可重复真值。本文仅审核源/测试契约，未重新执行这批产品测试。迁移每步记录实际通过、明确不支持、未测三类。

## 可选手动 APK A/B

新增提案 `.github/workflows/experiment-rust-apk-size.yaml` 只 `workflow_dispatch`，main 同 SHA，两个独立 runner、无共享 native target、无发布权限和签名秘密；只输出名字明确为 experimental/unsigned 的 CI artifact，并保存源码锁/feature/NDK/编译 profile/evidence/hash。

- `thin-lto-strip` 默认实验：baseline 显式 `-PcmfaRustReleaseProfile=original`（无 Cargo profile 覆盖）；candidate 显式 `-PcmfaRustReleaseProfile=thin-lto-strip`（thin LTO、1 codegen unit、strip symbols，保持默认 opt-level=3）。默认产品值改变后 baseline 仍保留原语义。
- `opt-size` 单独实验：baseline 显式 `original`；candidate `-PcmfaRustReleaseProfile=opt-size` 只设 `CARGO_PROFILE_RELEASE_OPT_LEVEL=s`，不同时启用 LTO/strip 覆盖，隔离优化级别变量。后续 fat LTO 或 z 另立单变量实验，不自动采用。
- 复用现有 Go native、Android JVM、Rust pin/ELF verifier；同源码单测在 baseline 运行一次，两个实验都组装 APK 并验证实际包内 ABI/manifest/serializer/native JNI。5e614f4 新 Linux offline host、Android 模块 lifecycle/control/bridge 是独立的纯领域或合成验证，不构建/嵌入 APK、不签名。实际 Rust FFI native 测试、设备验收仍需已有独立验证和真机，不能把 host fixture 当设备。
- 对两份 artifact 的 `size-metrics.json` 核对相同 SHA、NDK、Cargo.lock、Cargo.toml、Mihomo 及两组 Go go.mod/go.sum、Go/Java/CMake/clang、SDK build-tools 和 Gradle pin 与基线/候选参数；比较 `apk.bytes`、`apk.native` 各压缩/原字节、`native_stages` raw→merged→stripped。APK 解包 native SHA 必须与实际 AGP stripped 阶段一致；ELF 报告记录 section、LOAD、dynsym、DT_NEEDED、notes/build ID（如有）；ABI gates 不得因为实验而跳过。若 raw .so 缩小但 AGP strip 后最终 APK 几乎不变，则不采用昂贵 profile。
- **不发布、不改 tag/版本/签名、不替换正式下载链接**。默认候选只选择已通过严格 A/B 的 profile，保留 `original` 回退选项。任何 unsigned 或仅编译成功的包不等于生产兼容和设备性能验收。
- `strip=symbols` 在 Rust 原生库进入 AGP 之前删除符号表及调试信息；动态 JNI 导出仍验收。构建记录精确 profile、原生 SHA-256、ELF build ID（如存在）、锁和源 SHA，保留 A/B JSON/比较报告与 ELF 证据。未制作匹配候选机器码的未剥离符号包；不宣称可恢复完整 native 崩溃符号。`original` 是诊断重建选择，不可把它的符号地址冒充 optimized APK。
