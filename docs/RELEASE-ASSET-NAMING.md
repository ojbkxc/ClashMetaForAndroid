# 正式发布附件短名称约定

同一个产品版本 `v2.0.4` 只展示必要的系统、架构、内核和版本；仅发布实际验收的目标。旧 Go 用户依赖精确稳定 URL，因此已公开附件不直接改名、不删除旧地址。

| 产物 | 目标短名 |
|---|---|
| Android Go（仅 ARM64） | `Android-Go-v2.0.4.apk` |
| Android Rust（仅 ARM64，试用级别写在说明） | `Android-Rust-v2.0.4.apk` |
| Android Root 模块（仅通过真实可刷验收后） | `Android-Magisk-v2.0.4.zip` |
| Windows AMD64 / ARM64 | `Windows-amd64-v2.0.4.zip`、`Windows-arm64-v2.0.4.zip`；独立 `Windows-amd64-v2.0.4.exe` / `Windows-arm64-v2.0.4.exe` 为同源一键桌面启动器，命令行核心只留在 ZIP 内 |
| Linux AMD64 / ARM64 | `Linux-amd64-v2.0.4.tar.gz`、`Linux-arm64-v2.0.4.tar.gz` |
| macOS AMD64 / ARM64 | `macOS-amd64-v2.0.4.tar.gz`、`macOS-arm64-v2.0.4.tar.gz` |
| 独立宿主（平台和架构均需真实验收） | `Host-Linux-amd64-v2.0.4.tar.gz`；其他系统同规则 |
| 第一方签名插件（独立版本） | `smart-route-v1.0.0.lxwp`、`network-diagnostics-v1.0.0.lxwp` 等；内部 ID 保留 `blueplanet.`，市场索引精确绑定唯一资产名 |
| 校验 | APK 保留与精确文件名匹配的 `.sha256`；其他产物在发布门禁兼容统一清单后才考虑整理 `SHA256SUMS.txt` |

`ReleasePolicy` 新客户端兼容经同仓库/同 tag 精确命名的短 Go APK + sidecar + 明确版本 code；优先现有兼容 Go URL，拒绝重复/残缺旧 URL。不把短 Rust 名称自动识别为正式更新，试用渠道保持独立。现存用户的旧更新器只认 `cmfa-v2.0.4-alpha-arm64-v8a.apk(.sha256)`；使用短名需要经真实兼容迁移，当前正式发布 21 项附件保留。桌面打包器和归档/摘要验收已提供显式 `--name-style short` 模式，覆盖六个目标及对应 EXE；旧格式仍为默认，混用格式拒绝。统一发行角色清单和签名发布控制器尚需按同源全链路验收迁移，不能直接重命名线上附件。候选、未签名和构建证据名称不能冒充正式包。现阶段这是逐步迁移的命名约定，不声称所有平台改名并发布。

Windows 新构建使用同一批 staging 生成一键 EXE，并印证 ZIP 清单内的启动器 SHA-256、PE GUI 子系统、架构与运行时载荷摘要；两种架构都需原生 CI 启动/二次交接/退出测试通过。旧核心 EXE 仍按历史角色验收，不能冒充桌面启动器。
