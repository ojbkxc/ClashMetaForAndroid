# Android 纯 Rust 构建及等价性验收门

基线：`32ed0470eed9f1113f1980deb10df9b99f11b395`。当前公开 Go 和
现有 hybrid Rust 保持原样；hybrid 的 Rust 数据面仍依赖 Go 配置辅助库，不是纯 Rust。
计划新增实验选项 `-PcmfaEngine=rust -PcmfaRustNoGo=true`，仍是候选约定。
包名 `com.lxseek.alpha`、ARM64、现有 `CORE_ENGINE=rust` 保留，另须真实
`com.lxseek.alpha.CORE_PACKAGING=rust-pure` 元数据；不能通过改名让 hybrid 通过纯包验收。
不是新签名、不是同时安装两个同包名 APK，也未改变发版/更新路径。

## 已核实的 Go 依赖与切除范围

实际 32ed047 最终 dual CI 未签名 Go/Rust APK（run 52585439322，Go 18173126529、
Rust 18173850350）均含 DEX 的 48 个旧 `Bridge` native、15 个 MeowCore native；
Go APK 两个 so，hybrid 三个 so。实际 `libbridge.so` 的 48 个旧 JNI 导出并
`DT_NEEDED libclash.so`；`libclash.so` 带 `.note.go.buildid`、
`.gopclntab`、`.go.buildinfo`、`.go.fipsinfo`、`.go.module`、Go runtime/cgo
符号和 Go buildinfo 字节。Meow 自身收录 29 个 JNI 导出、只依赖 libc/dl/log/m，
未发现上述 Go 标记。原 native 库可用于对照但不复制、改名塞入纯包。

| 旧入口或调用链 | 迁移要求（尚未验收） |
| --- | --- |
| `core/build.gradle.kts` → golang plugin/CMake → libbridge → libclash | 独立纯构建图，零 Go 编译任务/执行及 CMake 链接；原 Go/hybrid 构建不变。 |
| `Bridge.kt` init → nativeInitImportOnly，`Clash.fetchAndValidate` → FetchAndValid | 不加载旧 bridge、无旧 Go native 定义；下载、重定向、TLS、安全转换和 staging 事务保留；真实失败取消，不写坏配置。 |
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
native owner 仅 MeowCore，基线 15 个描述符不可丢失，每个 native 声明须有对应 Meow JNI 导出；
旧 Bridge 即使有 Kotlin stub 也不得保留 native 定义或直接 native loader 引用。
保留原始 Globe JPEG/资源表/唯一实际编译布局/构造函数、策略/连接 IPC serializer/CREATOR 的校验，
不复用依赖旧 Go symbol 的 Globe/connection JNI 检查。这些检查不替代新的 Rust 功能回执测试。

门禁不能证明任意代码、反射、加密资源、运行期下载皆无隐藏依赖，必须和受控构建图、完整依赖
锁和源码审查、真实启动测试一起使用。现有真实 hybrid APK 必须拒绝，不能以删除两库/改标记
拼装出一个假成功包。原 Go/hybrid verifier 保持不变；不在本阶段签名发布。

## Golden parity 合同

机器可读计划见 `tools/pure-rust-parity-matrix.json`，引用已有 Go/hybrid 合成测试，**所有 pure
结果仍为 pending**。用同一合成输入及受控端点同时运行旧 Go/hybrid（对原业务含义的 reference）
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
