# 蓝星网络 · 跨平台演进与 AI 接手蓝图

> **定位**：本文是 [设计哲学](DESIGN-PHILOSOPHY.md) 与 [多平台边界](RUST-PLATFORM-BOUNDARY.md) 的**工程落地总清单与接手台账**。新会话或其他 AI 接手时，按本文「第 4 节清单」从第一个 `[ ]` 继续推进；严禁把目标设计、本地合成测试或交叉编译写成已发布或已真机验收。

## 1. 不可偏离的定位与工程红线

- **核心原则**：功能零缩水、原生集成优先、安装包最小化、后期单点维护。
- **技术选型**：
  - **Android**：保持原生 Kotlin UI + 共享 Rust 核心（`libmeow_android_ffi.so`），包名 `com.lxseek.alpha`、`arm64-v8a`、历史签名与升级兼容不变；老 Go/Mihomo 仅稳定维护 Android ARM64，不延伸桌面或服务端。
  - **Windows / macOS / Linux 桌面与无头服务端**：统一一套 Rust 守护服务 + 唯一轻量 Web UI；桌面可选系统 WebView 外壳（`tao` + `wry` + `tray-icon`），Linux 无头默认 `--no-default-features`（零 GTK/WebKit）；**不迁移 Electron / Flutter / 重型跨端渲染壳**。
  - **WASM / AIGX**：保持独立可选扩展与独立 Workspace 边界，`wasmi` 等扩展运行时**严禁**编入基础 APK 或默认基础包。
- **仓库硬约束（接手必读）**：
  1. `platform/rust-profile-import/src/*` 必须 **100% 自包含**（禁止 `../../rust-shared/` 引入，`tools/prepare_pure_profile.py` 仅拷贝 `src/` 目录）。
  2. `platform/rust-desktop-app/src/{runtime_security.rs,exit_probe.rs}` 必须保持**零 `crate::` 依赖**，CI 会以独立 `rustc --edition=2021 --test` 编译执行。
  3. **禁止**对 `platform/rust-desktop-app` 执行全局 `cargo fmt`（未触碰文件历史格式未统一，仅按修改点保持一致）；非桌面插件/IPC crate 强制 `cargo fmt --all -- --check` 与 `clippy --all-targets --all-features -- -D warnings`（CI 固定 Rust `1.100.1`）。
  4. **禁止**顺手修改 `Cargo.lock`、版本号、Release 资产、tag 或 `.github/workflows/`；依赖/协议/发布变更必须单独说明并获用户确认。
  5. **禁止** `git add -A`、提交 `target/` 目录或强推 `main`；动工前先 `git fetch origin main` 并检查在途 CI 与同事提交。

## 2. 三层目标架构与职责边界

| 层级 | 职责边界（唯一事实权威） | 当前实现事实 | 目标收敛形态 |
| --- | --- | --- | --- |
| **共享 Rust 业务层** | 代理核心（固定 `meow-rs` v0.34.1）、订阅解析/规范化、规则与网站/应用分流模型、流量周期聚合、测速/出口观测、控制面 JSON Schema 与错误码/脱敏 | `rust-profile-import` 已跨 Android/桌面复用；`rust-web-projection` 已存在但桌面 `traffic_history.rs` 仍保留平行实现 | 统一为主核心 Cargo Workspace，消除 `#[path = "../../rust-shared/..."]` 与重复 `Cargo.lock` |
| **薄 OS 平台适配层** | 系统代理、TUN/VPN、开机自启/服务注册（SCM / systemd / launchd）、受保护存储与 ACL、进程/应用归属查询、托盘与生命周期 | `rust-desktop-app/src/{core,sysproxy,autostart}.rs` 内仍有较多 `#[cfg(target_os = ...)]` 条件分支 | 按 `os/{windows,linux,macos}.rs` 隔离 + 统一 `PlatformAdapter` trait；Android 保持独立 Kotlin `VpnService` / JNI 适配 |
| **UI / CLI 层** | 只调用版本化 typed API 展示真实回执、发起受控操作；不复制持久化权威、不假造状态 | Android 原生 Kotlin UI；桌面 `platform/rust-desktop-app/ui/` 与 `platform/web-ui/` 两套并存 | Android 保留原生 UI；桌面/无头/Docker/NAS 合并为唯一一套轻 Web UI |

**「软件/应用分流」跨端模型**：
- 规则结构、优先级、冲突提示与持久化统一在共享 Rust 层；
- 底层识别按平台通过能力声明（`Capability`）对接：Android 走 `VpnService` UID/包名；Windows/macOS/Linux 在 TUN/系统接管就绪后对接 `PROCESS-NAME` / `PROCESS-PATH`；未满足前置条件时由后端返回真实不可用原因，UI 严禁假装生效。

## 3. 无损压小安装包的 4 个架构抓手

> 纯单文件 Rust 语法去重已在 Phase 0 基本收口，下一步体积收益来自以下结构级抓手：

1. **多二进制 BusyBox 子命令收口**：桌面便携包当前同时携带 `lxseek-desktop`、`lxseek`、`lxseek-cli`，各自静态链接了一份标准库/TLS/序列化库。**运行时**保持进程隔离（后台服务跑核心，前台普通用户跑 GUI/托盘）；**打包时**将 `lxseek` + `lxseek-cli` + 无头服务合并为单二进制多子命令，GUI 保留薄壳。
2. **唯一 Web UI + 构建期预压缩**：合并 `platform/rust-desktop-app/ui/` 与 `platform/web-ui/`，minify 后做 `gzip` 预压缩再 `include_bytes!`，HTTP 层按 `Accept-Encoding` 协商返回。
   - **已知坑点（必读）**：当前共 **8 个**测试脚本直接读取 `platform/rust-desktop-app/ui/desktop.js` 或 `desktop.html`（如 `desktop-*.test.cjs`、`tools/test_desktop_exit_ip_ui.js`、`tools/test_desktop_user_service_ui.js`、`tools/test_desktop_headless_runtime.py`）；其中 `tools/test_desktop_headless_runtime.py` 使用 `urllib` **默认不发送 `Accept-Encoding: gzip`**，服务端必须保留明文回退或同步更新契约。
3. **Geo 数据分级内置**：`Country.mmdb`（约 7.7 MB）与 `geosite.dat`（约 4.4 MB）是包体最大头。基础包保持离线可用，后续评估构建期裁剪明显无用分类；完整版与更新走独立签名数据包。
4. **发布编译策略实测落定**：仓库保留 Android 可选 `thin-lto-strip-s`（历史实验约可再减 ~19% APK，但默认仍维持 `thin-lto-strip`）。须完成同源真机吞吐、p95 延迟与 CPU 对比验收后再决定是否切换默认。

## 4. 可接手分阶段任务清单

### Phase 0 — 全仓 Rust 去重与体积精简（已完成）
- [x] **0.1** Wave A（`a4f19c4`）：`rust-profile-import` 共享归一路径与零分配检查；桌面端去多余 `Serialize`/`Deserialize` 派生并提取部分 handler；插件 crate 规范 JSON 编码与位掩码精简。
- [x] **0.2** Wave B（`5ffd4d3`）+ CI 修复（`60c4318`）：抽取 `platform/rust-shared/{calendar_util,linux_ipc_util}.rs` 并扩展 `hex_util.rs`；去除桌面 `median_of_medians` / `drift::sort` 并合并 `mutate_local_routes`；`handle_api` 其余 5 个分支提取为 `#[inline(never)]`；插件 `catalog.rs`/`data_catalog.rs`/`lxseek-plugin-manager.rs`/`lxseek-plugin-publisher.rs` 去 `serde_derive`；补全全特性测试导入并修复 Rust 1.100 clippy。

### Phase 1 — 桌面/无头模块整理与包体收敛（进行中）
- [x] **1.1** 拆分 `rust-desktop-app` 单文件巨兽：`server.rs`（2,543 → 755 行，拆出 `server/{http,handlers,tests}.rs`），`core.rs`（2,734 → 1,141 行，拆出 `core/{runtime_config,tests}.rs`）。行为与体积零回退（`lxseek-desktop` 实测仍为 `2,584,312 B`）。
- [ ] **1.2** 拆清平台适配边界：将 `core.rs` / `sysproxy.rs` / `autostart.rs` 中的 `#[cfg(target_os = ...)]` 逐步收敛至清晰的 OS 子模块，并沉淀统一 `PlatformAdapter` trait 边界（注意 `linux_user_service.rs` 等跨平台测试语义不变）。
- [ ] **1.3** 合并 `platform/rust-desktop-app/ui/` 与 `platform/web-ui/` 为唯一一套轻量 Web UI，并落地构建期 minify + gzip 预压缩（处理上述 `urllib` / 8 个测试脚本兼容坑点）。
- [ ] **1.4** 评估并落地桌面/无头侧 `lxseek` / `lxseek-cli` / 服务模式多子命令收口（保持运行时提权服务与 GUI 进程隔离，实测便携包总字节数变化）。
- [ ] **1.5** Windows（Wintun / SCM / ACL / 安装卸载 / 升级回滚）与 Linux（systemd / 桌面入口）真实环境验收。

### Phase 2 — Cargo Workspace 统一与跨端去重
- [ ] **2.1** 将 `platform/` 下 27 个独立 `Cargo.toml` 梳理收敛为「主核心 Workspace + 可选插件隔离 Workspace」（取代 `#[path = "../../rust-shared/..."]` 与重复 `Cargo.lock`；保持 `rust-profile-import` 自包含与 `wasmi` 隔离）。
- [ ] **2.2** 桌面/服务端直接复用 `rust-web-projection` 流量周期聚合与共享投影契约，消除与 `traffic_history.rs` 的平行实现。
- [ ] **2.3** 软件/应用分流跨端落地：共享规则与优先级模型 + 桌面 `PROCESS-NAME` / `PROCESS-PATH` 与 TUN 能力探测 + 真机验收。

### Phase 3 — 多平台扩展与包体终态
- [ ] **3.1** 基于稳定 Linux headless 扩展 Docker / NAS（非特权最小权限验证）。
- [ ] **3.2** macOS 签名公证与 NetworkExtension / `utun` 适配；按需推进 Android `thin-lto-strip-s` 同源真机吞吐/p95 延迟对照及 Geo 精简内置评估。
- [ ] **3.3** iOS / HarmonyOS NEXT 独立原生壳与系统网络扩展（复用同一 Rust 核心，未实测不得宣称支持）。

## 5. 实测体积与 CI 基线账本

> 口径说明：本地体积均在 Linux x86_64、`CARGO_INCREMENTAL=0`、release 下测得；Android APK 来自 GitHub CI `Verify pure Rust Android`。**均不等同于真机性能验收。**

| 产物 | 口径 | 早期基线 | `e326a99` | Wave A (`a4f19c4`) | Wave B (`5ffd4d3`) | Phase 1.1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `lxseek-desktop` (`--no-default-features`) | 本地 Linux x86_64 | 3,050,920 B | 2,668,712 B | 2,587,040 B | 2,584,312 B | **2,584,312 B** |
| `lxseek-plugin-manager` (`local-cli`) | 本地 Linux x86_64 | 638,104 B | — | 625,104 B | **610,064 B** | — |
| `lxseek-plugin-publisher` (`offline-publisher`) | 本地 Linux x86_64 | 479,360 B | — | 463,800 B | **460,256 B** | — |
| `lxseek-plugin-worker` (`worker`) | 本地 Linux x86_64 | 1,343,968 B | — | 1,323,848 B | **1,323,848 B** | — |
| `lxseek-control-fixture` (`control-fixture-cli`) | 本地 Linux x86_64 | 626,304 B | — | 626,304 B | **626,304 B** | — |
| `librust_profile_import.rlib` | 本地 Linux x86_64 | 2,585,842 B | 2,573,644 B | **2,543,572 B** | — | — |
| `cmfa-v2.0.5-rust-pure-alpha-arm64-v8a-unsigned.apk` | CI ARM64 (`53260893096`) | — | 25,528,327 B | **25,527,839 B** | （未动 APK 代码） | — |

已通过的关键 CI 基线：
- Wave A (`a4f19c4`)：`Verify pure Rust Android` (`53260893096`) success、`Desktop runtime security check` (`53260893105`) success、`Rust profile migration candidates` (`53260893098`) success、`Build Debug` (`53260893071`) success。
- Wave B (`5ffd4d3`)：`Desktop shell cross-OS checks` (`53261895188`) success、`Desktop runtime security check` (`53261895787`) success。
- CI 修复 (`60c4318`)：`Rust local read-only IPC` (`53262381897`) success、`Desktop runtime security check` (`53262381906`) success、`Build Debug` (`53262381909`) success。（`web-ui-check.yaml` 的 `paths:` 未包含 `platform/rust-shared/**`，本地已通过同等 `fmt` + `clippy -D warnings` + 54/54 测试。）

## 6. 下一位 AI 接手 3 步速查

1. 执行 `git fetch origin main && git status --short`，阅读 [AGENTS.md](../AGENTS.md)、[DESIGN-PHILOSOPHY.md](DESIGN-PHILOSOPHY.md) 与本文件，确认无冲突提交或红灯 CI。
2. 定位第 4 节清单中第一个 `[ ]` 项（**当前下一步：Phase 1.2**），只做该项的最小完备改动。
3. 跑完受影响测试（桌面必跑 `--no-default-features`、`--features website-policy-preview`、独立 `runtime_security.rs` / `exit_probe.rs`、`tools/test_desktop_headless_runtime.py` 与 JS/Python 回归；非桌面加 `fmt --check` 与 `clippy --all-targets --all-features -- -D warnings`），实测release 字节数并更新本文件 `[x]` 与第 5 节账本后再提交推送。
