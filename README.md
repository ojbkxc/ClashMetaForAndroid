# 蓝星网络 (LanXing Network)

蓝星网络是一款集成 V2Board 账户与订阅管理的网络代理客户端，源自 [ClashMetaForAndroid](https://github.com/MetaCubeX/ClashMetaForAndroid)。项目采用双内核路线：原 Go/Mihomo 继续稳定维护 Android ARM64 版本；新 Rust/[Meow](https://github.com/meow-rs/meow-rs) 以共享后台服务、版本化控制 API 和管理页面为基础，逐步扩展至多平台。现有 Android 用户配置、订阅与升级兼容性仍是优先保障事项。

**当前版本 v2.0.3** · [下载正式版](https://github.com/ojbkxc/ClashMetaForAndroid/releases/latest) · Android ARM64 正式版

## 产品路线与当前进度

| 版本 / 平台 | 当前状态与方向 |
|---|---|
| Android（Go/Mihomo） | 稳定维护，64 位 `arm64-v8a`；继续完善现有功能和兼容性，不新增 Go 桌面/服务端产品。 |
| Android（Rust/Meow） | 独立 ARM64 预览 APK；双版本均已完成测试构建，尚缺真机全量验收，Rust 与 Go 功能不完全等同。 |
| Linux（Rust/Meow） | 优先完成无桌面的独立后台服务、CLI 与 Web 管理；再扩展桌面。计划分别构建 amd64/arm64。 |
| Windows、macOS（Rust/Meow） | 计划分别构建 amd64/arm64 原生版本，验证系统服务、网络权限、驱动和签名。 |
| 其他形态 | Docker/NAS/OpenWrt、Android TV、iOS/iPadOS、HarmonyOS NEXT 为未来独立适配方向，须分别验证系统能力、许可、平台授权与真实构建，尚未发布。 |

- 仅面向现代 64 位系统，不支持 32 位或过老系统；各未来平台的最低系统版本以独立构建和验收结果为准。Android 保持当前声明的 SDK/ABI 要求及升级兼容性。
- 各平台采用一套 Rust 通用服务、API 和管理页面，系统网络、权限、开机自启由平台原生适配。开机自启目标默认开启并可关闭，保留用户已有明确选择；只在具备有效配置、系统授权及应恢复的服务状态时启动，不绕过权限。
- 目标是高性能、低资源消耗、精简 Rust 服务与依赖。当前 Android Rust 预览仍使用既有 Go 导入辅助库；近期 ARM64 **未签名测试 APK** 体积约为 Go 24.58 MiB、Rust 41.80 MiB，Rust 现阶段并不更小，运行时资源与桌面产物尚待实测。
- 持续完善共享 V2Board、订阅管理、单节点链接/二维码、按应用及网站分流、流量排行与主动出口 IP 检测。Go 应用分流已通过最新编译验收；Rust 本地应用规则还未接通生产，待身份校验、原生匹配与生效回执验收。订阅及二维码等新功能按各版本真实能力逐项交付；内置 DNS 等高级工具独立评估，默认尊重订阅配置。

详细的共享服务设计、各平台边界、资源目标与验收要求见 [Rust 多平台路线](docs/RUST-PLATFORM-BOUNDARY.md)。

- Linux x86_64 无桌面方向已完成固定 Meow v0.34.1 上游服务及 CLI 的主机构建、隔离配置校验与内置 Web 合成测试；这不是蓝星正式 Linux 版本，ARM64、正式体积及系统服务验证仍待完成。
- 未来 AI 控制通过通用、类型化且带权限的控制 API 接入；先预留能力声明、变更预览、实际核验与撤销，不内置常驻 AI 模型，不将凭据提供给模型。设计及 Sparkle 源码研究见 [跨平台与 AI 控制架构评审](docs/SPARKLE-PLATFORM-DESIGN-REVIEW.md)。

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
