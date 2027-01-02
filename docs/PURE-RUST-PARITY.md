# Android 纯 Rust 构建与验收

当前有三种 ARM64 构建，共用包名 `com.lxseek.alpha`。同一台手机只能安装其中一个版本。

| 选项 | 运行内核 | 订阅处理 | 构建目录 |
| --- | --- | --- | --- |
| 默认 | Mihomo | Go | `app/build` |
| `-PcmfaEngine=rust` | Meow | Go 辅助库 | `build-rust/app` |
| `-PcmfaEngine=rust -PcmfaRustNoGo=true` | Meow | Rust 校验和转换，Android 负责传输与安装 | `build-rust-pure/app` |

纯版供开发验收。界面保留 Kotlin。版本号和签名策略沿用主项目，构建流程只上传未签名 APK 和摘要。
同一版本号不能触发应用内升级。纯版只接受自己的构建编号标记、文件名和签名校验。商用版本仍按原发布流程维护。

## 复现纯版

使用 JDK 21、SDK 35、NDK 29.0.14206865、Rust 1.100.1 和 `aarch64-linux-android` 目标。
依赖和命令见 [构建工作流](../.github/workflows/build-pure-rust.yaml)。无需初始化 Go 子模块。
在没有本地签名配置的干净检出中执行以下命令。

```sh
python3 -B core/src/rust/test_profile_jni.py
python3 -B tools/test_pure_meow_loader.py
./gradlew -PcmfaEngine=rust -PcmfaRustNoGo=true \
  app:testAlphaDebugUnitTest core:testAlphaDebugUnitTest common:testAlphaDebugUnitTest \
  service:testAlphaDebugUnitTest v2board:testAlphaDebugUnitTest :app:assembleAlphaRelease
python3 -B .github/scripts/verify-pure-rust-apk.py \
  --aapt2 "$ANDROID_HOME/build-tools/35.0.0/aapt2" --version-code 200046 \
  build-rust-pure/app/outputs/apk/alpha/release/*.apk
```

Linux 端的内核测试使用与 Android 构建相同的固定源码和补丁。它通过真实的 Meow 校验器载入
合成的 Hy2、VLESS 和 AnyTLS 配置，拒绝无效 UUID，在 1 MiB 调用线程中启动和停止内核。
控制接口仅绑定回环地址，分别检查未携带和携带会话凭据时的响应。该测试不拨号，不接管系统流量。
通过后仍须在 Android 设备上验证 TUN 和运营商网络。

原生库仅有 `libmeow_android_ffi.so`。Gradle 排除旧 Bridge 及其加载器，只在纯版 MeowCore 中声明
`nativeProfile`。只有 `filesDir/processing` 可写入候选配置，已安装订阅的读取限于对应 UUID 目录。
下载限制为 HTTPS、同源跳转、完整 200 响应和最多 8 MiB 解压内容。取消会中断活动请求。
主响应提供流量和有效期，校验失败保留原安装记录。两份离线 Geo 资源和许可文件均保留。

支持静态 YAML、JSON、单层 Base64 包装及可精确回导的本地 Hy2、AnyTLS 单节点。
VLESS 支持范围以静态字段和 Meow 实际校验为准。含显式 xudp 的 VLESS 分享链接、
外部供应器和不支持的字段仍会被拒绝。应用和网站分流准备接口已接入，真实分流开关保持关闭。
拉取的 sing-box 节点订阅中，AnyTLS 两项会话时间支持规范正整数秒、分钟、小时，精确换算为秒；
保留原有十年上限、认证与 TLS 校验，拒绝非规范或不支持的时长表达式。本地文件的原生配置入口不变。
静态 `select` 组中，无有效筛选、无重复或重叠成员的 `include-all`/
`include-all-proxies` 仅在运行态展开为原有显式成员后接排序的静态节点。原订阅字节与规则不变；
超出单组、总成员及运行态字节限制的候选拒绝，复杂筛选、重叠与其他组类型仍沿用原有处理，不能宣称完全等价。
VLESS 普通 TLS（显式启用 TLS、未跳过证书校验、不含 Reality 参数）允许原生配置中显式空的 `encryption`；
两个固定内核将它与无额外 VLESS 加密层等价处理。原始字段不改写，TLS、证书、认证及 Reality 既有要求不降低。
完整的设备、升级和网络证据仍须按下表和验收矩阵提供。

## 已核实的 Go 依赖与切除范围

实际 32ed047 最终 dual CI 未签名 Go/Rust APK（run 52585439322，Go 18173126529、
Rust 18173850350）均含 DEX 的 48 个旧 `Bridge` native、15 个 MeowCore native；
Go APK 两个 so，hybrid 三个 so。实际 `libbridge.so` 的 48 个旧 JNI 导出并
`DT_NEEDED libclash.so`；`libclash.so` 带 `.note.go.buildid`、
`.gopclntab`、`.go.buildinfo`、`.go.fipsinfo`、`.go.module`、Go runtime/cgo
符号和 Go buildinfo 字节。Meow 自身收录 29 个 JNI 导出、只依赖 libc/dl/log/m，
未发现上述 Go 标记。原 native 库可用于对照但不复制、改名塞入纯包。

| 旧入口或调用链 | 迁移要求与设备验收范围 |
| --- | --- |
| `core/build.gradle.kts` → golang plugin/CMake → libbridge → libclash | 独立纯构建图，零 Go 编译任务/执行及 CMake 链接；原 Go/hybrid 构建不变。 |
| `Bridge.kt` init → nativeInitImportOnly，`Clash.fetchAndValid` → FetchAndValid | 不加载旧 bridge、无旧 Go native 定义；下载、重定向、TLS、安全转换和 staging 事务保留；真实失败取消，不写坏配置。 |
| `RustProfile.read` → nativeRustProfileCheck | 独立 Rust 严格校验、保留原始配置，真正 Meow runtime validation 与实际加载必须通过，不用覆盖错误或假成功。 |
| `RustProfile.mode`、`Clash` override read/write/clear | 现有 mode 语义及持久化兼容；未知/Go-only 字段保留且拒错误覆写；无 Go importer 初始化。 |
| `Clash.queryHomeRegionNames` | 同一配置真实静态名称/已确认 provider 规则；不读到未知时编造国家点。 |
| `RustNodeShareRuntime` 的 query/export Rust shares | 仅原来可授权分享的本地节点，自有 profile/digest/选择票据、准确编码及回导；不暴露 URL/账户授权订阅凭据，不造组 URI。 |
| `LocalPurposeRoutes` → nativePrepareRustLocalPolicyBytes | 当前 hybrid 主开关仍关闭；纯 Rust 若尚不能精确编译规则和返回真实回执，同样保持关闭。旧 Go 政策独立保留，不能宣称新 Rust 已经具备 Go 分流。 |
| `Clash` 其他 Bridge data-plane 入口、日志与诊断 | 原 Go 保持；纯 Rust 根据真实 capability/receipts 使用 Rust，未实现须明确 unsupported/no evidence，不引入自动 Go fallback 或无意直连。 |

## 实物构建门禁（先静态，再功能）

新独立 `.github/scripts/verify-pure-rust-apk.py --aapt2 <sdk-aapt2> --version-code <code> <apk>`：
只接受实验 unsigned 实物、确切包名/version/两个 manifest 标记、ARM64。唯一可执行
native 成员 `lib/arm64-v8a/libmeow_android_ffi.so`（未来增加纯 Rust JNI 库须独立审核
并修改白名单）；拒绝 libbridge/libclash、额外 native、嵌套可执行归档、意外 ABI、重复/非法 ZIP
成员、CRC 或许可差异。复用已核实的原 Meow ELF API21、16 KiB LOAD 对齐及 JNI 导出检查；
另检查 actual ELF 静态/动态符号、Go buildinfo/section/note/runtime/cgo marker、平台 `DT_NEEDED` 闭包，
禁止旧 Bridge export、RPATH/RUNPATH/TEXTREL。解析每个 DEX 的实际 class_data：
native owner 仅 MeowCore。基线 15 个方法和新增的 nativeProfile 共 16 个描述符均须有对应 JNI 导出。
旧 Bridge 即使有 Kotlin stub 也不得保留 native 定义或直接 native loader 引用。
保留原始 Globe JPEG/资源表/唯一实际编译布局/构造函数、策略/连接 IPC serializer/CREATOR 的校验，
不复用依赖旧 Go symbol 的 Globe/connection JNI 检查。这些检查不替代新的 Rust 功能回执测试。

门禁不能证明任意代码、反射、加密资源、运行期下载皆无隐藏依赖，必须和受控构建图、完整依赖
锁和源码审查、真实启动测试一起使用。现有真实 hybrid APK 必须拒绝，不能以删除两库/改标记
拼装出一个假成功包。原 Go/hybrid verifier 保持不变；不在本阶段签名发布。

## Golden parity 合同

机器可读计划见 `tools/pure-rust-parity-matrix.json`，引用已有 Go/hybrid 合成测试，**11 组均需完整证据才能通过**。用同一合成输入及受控端点同时运行旧 Go/hybrid（对原业务含义的 reference）
与纯 Rust（candidate）。保存 source commit/pins、输入 SHA、结果码、脱敏结构图/字段及 receiver
实际回执；不公开测试认证字符串，不保存私有订阅、真实账户、节点密钥、域名历史或流量。对保真
格式验证原始字节/原始订阅路径未变；仅在业务等价时比较规范化结果；不以 YAML 文本顺序、错误
文案或单个 HTTP 200 冒充等价。候选失败保留上一有效配置，不能靠 silently dropping fields、
虚构默认、切回 Go、降级协议等行为通过。对 Go 可而现有 hybrid 不可的功能分别标注基线差异；
不能把已有明确 unsupported 说成已全面支持，也不能降低本已可用的功能。设备/协议/生命周期、
安装升级/真实分流、实际网络和 UI 必须有独立真实验收。未通过任何必要项均不正式发布。

## 32ed047 实测大小预算（非纯包实测）

| 压缩 ZIP 类别（字节） | Go | hybrid Rust |
| --- | ---: | ---: |
| Native | 15,464,655 | 30,511,972 |
| DEX | 1,636,577 | 1,639,437 |
| Geo 原始规则数据 | 5,565,307 | 5,565,307 |
| 资源/manifest | 3,206,479 | 3,206,483 |
| Notices | 4,265 | 5,530 |
| 其他 assets | 879 | 887 |
| 其他 ZIP 成员 | 53,142 | 53,142 |
| ZIP 头及对齐等 | 104,884 | 105,319 |
| 实际总量 | 26,036,188 | 41,088,077 |

同源真实 APK SHA256 分别
`cb6cca8f11114fdf2d45467f677a880a8e25ea20c6022ba694cd21bc96d48529`、
`5c6bf755ac0440d569dbf5520bd9fac6a55165994529e54a438fdfc461fccf12`，
与 CI sidecar 一致；均无签名、未设备验收。移除 hybrid 自带 libclash（压缩
15,454,257 B）+ libbridge（10,398 B）的纯算术估计是 25,623,422 B，比同源 Go
低 412,766 B；还未计 parser/JNI/DEX/ZIP 布局新增。因此不可称纯 Rust 已更小。
现有公开 Go 25,801,165 B 是另一提交的已签名包，不是同源 A/B。两 APK 各有 27 个
相同内容 SHA 的成员组（理论冗余压缩字节 121,206），资源去重须证明 ID/密度/主题等价；
不删 Geo、规则、协议、许可或功能来凑体积。优先复用 Rust 既有依赖、避免重复解析/TLS
依赖与重复资源；最终实际 pure APK 必须通过功能门禁后再比较同条件的包体，
运行时 CPU/RSS/耗电与速度须另实测。


### 原生加载与宿主 JNI 实验的独立验收

2027-01-01 主线 `d54b826` 的 [CI 53028767245](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/53028767245) 中，固定 Meow 原生配置加载 4+2+1+1 项全部实际通过，含混合 22 节点真实格式 Geo 测试库及 HY2/VLESS/AnyTLS 参数共享合成样本。原有加载回执继续作为 main 自动验证，不能将其等同于 Android VPN/TUN 真机生命周期。

额外的 Linux AMD64 桌面 JVM 实验在 `System.load()` 阶段失败（`jni-linkage`，`UNKNOWN/OTHER`；ELF64 AMD64 DYN，5 个动态依赖，239 个未定义全局符号）。未执行到 nativeInit、原生启停或 JNI 鉴权；尚无证据确定具体缺失依赖或符号，也不是已签名 Android APK 缺陷的证明。独立 `experimental-pinned-jni-lifecycle.yaml` 仅手动触发，保留严格回执、托管 CI 独立回环网络、无真实节点及失败即红色的条件，不设 continue-on-error、不更改生产内核或提供假符号。待宿主环境/ABI 有实际变化或有适用 Android 设备后继续验证，不盲目重试同一宿主。实际 Android JNI/TUN、设备权限及完整连接生命周期仍须单独验收。


- Rust Android 生命周期（main 开发中）：停止先注销控制端点及就绪信息，Native owner 和控制凭据回读确认退休后才允许重新启动。停止未确认时保留 Native 所有权、阻止配置切换后直接再启动；仅关闭 Kotlin 持有的 TUN dup，原 Android descriptor 仍由原拥有者关闭。普通清理错误用有限补充码保留原始安全错误，取消与严重异常原样传播；Go 行为不变。该回读只证明 Native 引擎所有权退休，不证明全部 Native worker/TUN 退出时限，也不替代设备验收。

- 国际化域名兼容：纯 Rust 运行配置对 `DOMAIN`、`DOMAIN-SUFFIX` 中合法非 ASCII 域名执行严格 IDNA/UTS #46 ASCII 转换；保留原订阅字节、规则顺序和策略目标，不删除规则，也不转换关键字、正则或通配符规则。非法国际化域名继续拒绝。合成样本验证原生加载和域名边界匹配；不等同于 Go 的全部匹配语义或 Android 真机连接验收。

- 基础访问对照 Go 的开发增量：HY2 显式 `port` 配合 `ports` 为合法单一整数（1–65535）时保留原标量与 TLS/认证；拒绝无效值。运行态保留两个 DNS 策略映射的文档顺序（重叠域名按固定内核已有的后写优先规则），其他映射和节点指纹保持原有规范。Android 物理网络 DNS 通知为 Go 保留原 `host:port` 表示，为 Rust 传递固定 Meow 接受的裸 IP 与数字 IPv6 scope。TUN 的 JNI socket protector 安装失败时明确停止启动，不把未保护的连接报告成功。以上为源码和合成回归范围；仍需同源 Android ARM64 与真实设备验证 DNS、协议连接、流量和重启，不等同于全部 Go 功能已经移植。

### 订阅 IDNA 与本地分流启动回归

普通 Rust 订阅加载已经对合法完整 DOMAIN / DOMAIN-SUFFIX 的 Unicode
域名执行严格 IDNA 转换。Android 本地分流编译入口（包括无自定义分流）
必须共享同一转换，确保预期规则回执与实际运行时的 ASCII 域名一致。原始订阅
字节、规则顺序、目标、DNS、节点、代理组及应用身份校验均保留；非法 IDN
及不应转换的 DOMAIN-KEYWORD 不因此放行。Go 的历史 Unicode 策略拒绝
Oracle 保留，并明确测试这一处 Rust 与 Go 的转换差别。
合成 22 节点、Geo 规则和分流覆盖的离线测试不替代 Android 真机 TUN 验收。
