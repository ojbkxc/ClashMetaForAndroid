# Go 全链路行为对照标准与 Rust 渐进替换规范

> 本文档把现有 Android Go/Mihomo 正式版从**下载订阅 → 解析与 14 步标准化补丁 → 准备 Geo/DNS → 配置加载与热重载 → 启动 VPN/TUN → 控制面与观测**的整条真实行为固化为可机器校验的黄金对照标准，再通过 `tools/parity/` 双跑差分套件与单调递减的差距账本（`tools/parity/gap-ledger.json`）逐步替换为纯 Rust（Meow），杜绝「撞到一个字段修一个字段」和隐蔽行为回退。

## 1. 六阶段 Go 黄金标准（代码级锚点）

### S1：订阅获取、安全约束与原子暂存
- **Go 参考实现**：
  - `service/src/main/java/com/github/kr328/clash/service/ProfileProcessor.kt`（`profileLock` + `processLock`、staging 事务、取消边界、Room + 文件系统配对替换）
  - `core/src/main/golang/native/config/fetch.go`（`openUrl`、`fetch`、`FetchAndValid`）
  - `core/src/main/golang/native/config/subscription_download.go`（`subscriptionClient`、`sameHTTPSOrigin`、`requestSubscription`、`subscriptionBody`、`storeDownload`）
  - `core/src/main/golang/native/config/subscription_import.go`（`normalizePrimarySubscription`、10 种 URI 协议、`canonicalSSR`、单层 Base64、sing-box JSON、原生保真）
- **必须遵守的不变量**：
  1. 传输安全：仅允许 `https://`（TLS ≥ 1.2、禁止 userinfo、同源重定向 `< 5` 跳、重定向清空 `Referer`）或 `content://`；`User-Agent: ClashMetaForAndroid/<version>`。
  2. 建连与重试：Go 在 VPN 运行时优先走 `inner.HandleTcp`（失败回退直连）；首次拿到连接前遇到 `EOF`/`ECONNRESET`/`EPIPE`/超时自动安全重试 1 次。
  3. 响应完整性与元数据：接受 `200..299`（拒绝 `204/205/206`）；主响应提取脱敏 `Subscription-Userinfo` 与 `Profile-Update-Interval`。
  4. 刷新保真与原子性：强制刷新时读取旧主配置以保持生成 WS `User-Agent` 稳定；写入临时文件 + `fsync` + 同目录原子 `rename`，失败或取消不破坏已有 `imported/<uuid>`；原生 Clash YAML/JSON 原始字节不被改写。
  5. 远程 Provider 预拉取：Go 遍历 `proxy-providers` / `rule-providers` 按同源 HTTPS 预拉到 `processing/providers/<hash>` 并上报 `FetchProviders` 进度。

### S2：解析、14 步标准化补丁与双槽覆写合并
- **Go 参考实现**：
  - `core/src/main/golang/native/config/process.go`（精确 14 步 `processors` 流水线）
  - `core/src/main/golang/native/config/override.go`（Persist + Session 双槽原子持久化）
  - `core/src/main/golang/native/config/defaults.go`（内置 DNS 列表、`28.0.0.0/8`、`defaultFakeIPFilter`）
  - `core/src/main/golang/native/config/proxies.go`（`patchProxies` 协议字段归一化）
- **精确 14 步流水线**：
  1. `patchExternalController`（先清订阅自带 controller，保证仅覆写可启用）
  2. `patchOverride`（Persist → Session 依次合并；`proxy-server-nameserver` 三态：未显式覆写且 `dns.enable==false` 或未写列表时默认 `["https://doh.pub/dns-query", "tls://223.5.5.5:853"]`，显式 `null` 跟随配置，显式 `[]` 保持空）
  3. `patchGeneral`（清 `interface-name`、`routing-mark`）
  4. `patchProfile`（`store-selected=false`、`store-fake-ip=true`）
  5. `patchDns`（若 `!dns.enable`，整块切内置 Android DNS `useBuiltinDNS` 并仅保留节点解析 DNS；若 `append-system-dns=true`，向 `nameserver` 追加 `"system://"`）
  6. `patchTun`（关闭配置自带 `tun`，由 Android `VpnService` 独占）
  7. `patchListeners`（仅移除 `tproxy`/`redir`/`tun` listener）
  8. `patchProviders`（把 provider 路径解析到 `<profileDir>/providers/...`）
  9. `patchProxies`（`hy2→hysteria2` 与协议类型小写规整；`vless`/`vmess` 互补 `servername`；`hysteria2`/`anytls`/`tuic`/`trojan`/`hysteria` 互补 `sni`；Reality 自动补 `tls: true` 与 `client-fingerprint`；HY2 `obfs: none/plain/""` 清理 `obfs-password`）
  10. `validateAnyTLSPorts`
  11. `validateRealityOptions`
  12. `patchAutomaticHintMembers`
  13. `patchGroupHealth`（静态组 `http://www.gstatic.com/generate_204` 规整为 HTTPS 并补 `expected-status: "204"`）
  14. `validConfig`（至少含 `proxies` 或 `proxy-providers`，且 `ui-subtitle-pattern` 正则合法）

### S3：Geo 数据库与物理网络 / 系统 DNS 准备
- **Go 参考实现**：
  - `service/src/main/java/com/github/kr328/clash/service/GeoDatabaseFiles.kt`（跨进程文件锁 + 临时文件原子安装；Go 用 `geoip.metadb` + `geosite.dat`，Rust 用 `Country.mmdb` + `geosite.dat`）
  - `service/src/main/java/com/github/kr328/clash/service/clash/module/NetworkObserveModule.kt`（物理网卡优先级 Wi-Fi > Ethernet > USB > BT > Cellular > Satellite；原子推送 DNS 变化与切网重置；`NodeProbeNetwork` 物理直连测速绑定）
  - `service/src/main/java/com/github/kr328/clash/service/util/Address.kt`（Go 传 `host:port`，Rust Meow 传裸 IP 与数字 IPv6 scope）
- **核心不变量**：
  - 用户手动导入 Geo 文件不能损坏现役文件，且在 Rust 模式下导入 Country MMDB 落盘到独立的 `RustCountry.mmdb`（避免与 Go 的 `Meta-geoip0` 冲突，`4134294`），同时校验与启动阶段共享相同的 `CaptivePortalPolicy::disabled()` 策略。
  - DNS 策略映射顺序（`nameserver-policy`、`proxy-server-nameserver-policy`）及 `fallback-filter` 语义须与 Go 明确对照（固定 Meow `fallback-filter.geosite` 缺口见 `docs/DNS-FALLBACK-GEOSITE-GAP.md`）。

### S4：配置加载、选节点恢复、本地补充分流与热重载
- **Go 参考实现**：
  - `service/src/main/java/com/github/kr328/clash/service/clash/module/ConfigurationModule.kt`
  - `core/src/main/golang/native/config/load.go`（`profileLoadLock`、全量解析与分流编译通过后再 `hub.ApplyConfig`、失败保留旧配置不断网）
  - `service/src/main/java/com/github/kr328/clash/service/route/LocalPurposeRoutes.kt`
- **核心不变量**：
  - 订阅刷新、切换订阅、修改覆写或分流规则时，Go 支持运行态热重载；失败不破坏原配置、不虚报 Ready。
  - `SelectionDao` 恢复手动节点选择时，Go 自动清理失效组/节点记录并继续启动，不因节点改名阻断连接。

### S5：VPN / TUN 建立、数据面参数与生命周期
- **Go 参考实现**：
  - `service/src/main/java/com/github/kr328/clash/service/TunService.kt`
  - `service/src/main/java/com/github/kr328/clash/service/clash/module/TunModule.kt`
  - `core/src/main/golang/native/tun/tun.go`
- **核心不变量**：
  - `VpnService.Builder` 配置（IPv4/IPv6 地址与路由、绕过局域网、应用白/黑名单、虚拟 DNS、`allowBypass`、可选 `systemProxy` 回环 HTTP 代理、MTU、TUN stack、DNS 劫持、`VpnService.protect`、API 29+ UID 归属）与 native TUN 参数完全一致。
  - `protect` 安装失败或 TUN 注册失败必须显式中止启动；停止/撤销/重启必须通过 owner 围栏干净释放句柄与控制凭据。

### S6：运行态控制面、测速、连接与流量观测
- **Go 参考实现**：
  - `core/src/main/java/com/github/kr328/clash/core/Clash.kt`
  - `core/src/main/golang/native/tunnel/`（策略组查询/切换/测速、单节点入口与网站联合测速 `retestNode`、活跃连接与流量聚合、日志流、离线地区投影）

---

## 2. 可执行双跑差分门禁（`tools/parity/`）

| 文件 | 作用 |
|---|---|
| `tools/parity/corpus/` + `manifest.json` | 12 组离线合成黄金语料（覆盖 S1–S5 常见真实订阅结构与反向安全用例，零真实密钥/真实 URL，全量固定 SHA-256） |
| `tools/parity/schema.json` | 脱敏可观测输出契约定义（不记录密码/UUID/密钥原文） |
| `tools/parity/go-reference-golden.json` | Go 实跑参考输出快照，由 `core/src/main/golang/native/config/go_pipeline_reference_test.go` 在 `Build Debug` CI 中实时校验防漂移 |
| `tools/parity/gap-ledger.json` | 显式差距账本（记录每条未对齐项的阶段、严重度、归属层、基础必达标记与收口目标） |
| `platform/rust-profile-import/tests/go_pipeline_parity.rs` | Rust 候选差分门禁：同输入实跑 `rust-profile-import`，比对 `go-reference-golden.json` 与 `gap-ledger.json` |
| `tools/parity/check_parity.py` + `test_check_parity.py` | 语料完整性、快照与差距账本结构校验脚本，接入 `rust-profile-migration-check.yaml` CI |

**CI 硬规则**：
1. 任何**未登记**的 Go/Rust 行为分歧 → **CI 立即失败**。
2. 任何已修复对齐但**未从 `gap-ledger.json` 删除**的过时差距 → **CI 立即失败**（确保差距账本单调递减）。
3. 所有反向非法语料（缺凭据、空节点等）**双方必须同时拒绝**，不允许登记差距豁免。

---

## 3. 基础必达基线与分阶段替换清单（S1–S6 全部属于基础功能，按流水线顺序收口）

**S1–S5 覆盖下载、解析/补丁/覆写、Geo/DNS、加载/热重载/选节点/本地分流、VPN/TUN 启停与生命周期，全部属于代理客户端的基础必达功能（Mandatory Baseline），不作为可选远期项推迟。** 替换按流水线顺序逐段对齐并在 `gap-ledger.json` 中逐条销账，与 `tools/pure-rust-parity-matrix.json` 11 项验收联动：

| 阶段 | 基础必达目标 | 当前状态 |
|---|---|---|
| **标尺基础设施** | 落地本规范、12 组黄金语料、Go 实时参考校验、Rust 双跑差分门禁、全量差距账本与 CI 联动 | **已接入 CI** |
| **S1 订阅下载与事务** | ① 已对齐：`OkHttpClient` HTTP/1.1 + `Proxy.NO_PROXY` + `Connection: close` + R8 显式元数据序列化（`4134294`）；② 待收口：首次建连前网络重置 1 次安全重试、状态码/重定向上限对齐、强制刷新保留旧 WS `User-Agent`，以及 `proxy-providers` / `rule-providers` 预拉取 | **部分已销账**，余项已入账 |
| **S2 解析、14 步补丁与覆写** | ① 已对齐：`hy2` 与大小写协议规整、`servername→sni` 互补、HY2 `obfs: none/plain` 运行态剥离、校验/启动统一策略（`4134294`）；② 待收口：`dns.enable: false` / 缺省 DNS 自动内置化与 `proxy-server-nameserver` 三态对齐、策略组 `include-all`/`filter`/`url-test` 展开对齐、完整 Persist+Session 覆写存储、`sniffer` 运行态保留 | **部分已销账**，余项已入账 |
| **S3 Geo 与系统 DNS** | ① 已对齐：`RustCountry.mmdb` 隔离 Go `Meta-geoip0` 碰撞与校验态注入系统 DNS（`4134294`）、物理网口 DNS 裸 IP/IPv6 scope 与 DNS 策略顺序（`9dfbc61`）；② 待收口：首启最多等待 3 秒由当前网络观察器实际发布物理 DNS，冷导入及网络消失仍须验证；联合上游修复 `fallback-filter.geosite` | **部分已销账**，余项已入账 |
| **S4 配置加载、选节点、热重载与分流** | 解除 `PROFILE_RELOAD` 硬拒绝实现运行态安全热重载/切订阅；Rust 启动仅跳过当前认证控制器证实已不存在的历史组/节点，保留共享 Go 选择，未确认的恢复仍失败；验收并开放 `LocalPurposeRoutes` 应用/网站分流 | 差距已入账，待按 S4 状态机对齐 |
| **S5 VPN/TUN 与生命周期** | 贯通 `store.tunStackMode` / `store.dnsHijacking` / `store.systemProxy`（回环 HTTP）与 MTU 契约，补齐 `SuspendModule` / `TimeZoneModule` / 生命周期全状态机对齐与真机实测；Rust Ready 必须收到当前所有者的新 TUN 附加回执 | 差距已入账（`protect` 失败围栏已在 `9dfbc61` 落地） |
| **S6 控制面与观测** | 补齐实时内核日志流（`subscribeLogcat`）、单节点入口测速（`retestNode`）及诊断缓存清理 | 差距已入账 |

> **证据边界**：主机合成与 CI 双跑差分能严格证明解析、转换、配置加载与状态机等价性，但不能替代真机 Android VPN/TUN、真实网络切换、覆写升级与功耗实测。
