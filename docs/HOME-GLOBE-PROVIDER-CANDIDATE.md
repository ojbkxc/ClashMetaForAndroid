# 数字地球：已加载 provider 目录候选（未接生产）

## 状态与证据

基线 main `c442f6bd4a4a7cb2f147dba22f5d3b9907d51186`，固定 Mihomo
`d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0` 加项目已有诊断补丁。本候选
只编入 `_test.go` 和 JVM 测试，不注册 JNI/Binder、不加载配置、不触发 provider
初始化、更新、Touch、健康检查或真实网络活动。

验证官方 Go 1.26.12 摘要后，以离线依赖运行四项固定源测试，普通 4/4（0.011s），
race 4/4（1.051s）；使用真实 Common 地区分类器的 Kotlin 投影测试 1/1。
覆盖实际 Selector/Proxy/Base、内存 InlineProvider、已加载 provider 版本变化、
同版本缓存、歧义回退、已知超大目录拒绝。不是 Android 运行接线、真机耗电或
完整 provider 功能验收。

## 数据边界

首页继续显示真实静态订阅标签与已确认当前叶。Go 动态标记只表示当前实际
Rule/Global 组中经过过滤的已加载叶名称标签，不代表地理出口、可达性、连接路径、
在线状态或完整订阅目录。不得查询 provider URL、未授权磁盘数据、凭据、公共网络；
不触发更新、测速或选路。Rust Android 当前严格配置门禁不支持
`proxy-providers/use`，继续静态与已确认叶，绝不为地球放开门禁。

固定 Mihomo `GroupBase.GetProxies(false)` 缓存未命中时会先计算所有成员，
前置 Count 不构成竞争期间硬限。生产只能复用已发生的成员读取，便宜版本确认，
新增投影本身有界；如需严格限制任意组读，须另审只读
`TryPeekCachedMembers(max)` 及原 mutex 下有界 provider 版本+成员快照，
未实现，不变更选路或健康任务。

## 后续实施（未接生产）

1. 在已有 `profileLoadLock` 保存私有 profile UUID、load epoch、controller 安全状态、
   root/provider 实例注册表。新加载/默认/失败作废，只有实际 ApplyConfig 和已有
   overlay 验收成功、四种外部 controller 均禁用时发布。
2. 用非阻塞原锁、原 `QuerySelectedHomeProxy` 读取窗口观察确切 root/group/owner、
   版本向量和既有 `g.Proxies()` 返回成员，不增加 group 枚举；超过4096、竞争、
   歧义、无法确认对象归属、无已确认叶时 unavailable。复用原 selected leaf
   语义，版本一致才缓存。非网络只读。
3. 服务先在 `ProfileProcessor.tryRead` 中确认 loaded profile、readyGeneration、
   mode/group，再调用组合读取；名单只留服务内部，最多4096、每名称512字节和总预算。
   分类后复核原生版本 token（无成员枚举）、active/loaded/ready generation。
   Binder 仅限唯一 ISO IDs（最多249）、available、ready generation、无凭据的
   opaque scope；失败不影响合法原节点回执。真实 R8/serializer 门禁。
4. UI 动态与静态目录分离，只叠加同确认 scope；切 profile/mode/group、Busy、
   连接/断开、离开前台或超时清动态。原有刷新只校验廉价版本，新版本一次分类。
   不加后台计时器。能明确确认时展示，不能时保留现有静态回退。

后续必须完成固定上游真实并发测试、JNI/service scope 与容量测试、两版 ARM64
及真机弱网、订阅切换、主题/屏幕和耗电验收；在此之前不得宣称运行时支持。

## B/C 候选验收记录（40acbce 基线）

- B：原成员读取的可选观察器默认不启用。与真实固定 Selector 及既有
  readback 的调用计数逐项比较，两次原有确认合计均为3次 Proxies、6次
  Unwrap，0次 Touch；同名兄弟节点替换、无效/超限/null 成员只撤销
  观察，不改变原有效选中叶。目标测试普通/race 各10/10，完整
  tunnel 套件通过（3.110s）。
- C：真实现有 profileLoadLock 的安装代次候选2/2，包含四种外部 controller
  拒绝、繁忙锁、相同UUID重载、一次性失败代次撤销；组合观察候选
  将 B 的已读成员与 A 的实际 provider 版本检查组合，目标
  tunnel 测试普通/race 各12/12，config 测试普通/race 各2/2。
  测试包装器转发真实 Selector 的 EmptyFallback，不伪造默认值。
- 仍未连通两个包的生产 owner/读取、JNI、Service 或 UI。没有新增
  provider 网络操作和定时器；未验真机，不将候选结果宣称为已上线。

## D1/D2：32ed047 基线的原生候选（仍无生产注册）

- D1 在实际两个配置应用路径、既有 profileLoadLock 下登记 native owner 代次；
  新加载立刻释放旧目录引用，失败/default/错误对象不得发布。同代只发布一次；
  默认 parser 四地址为空且 Controller 非 nil 的真实 fixture 通过。
  upstream controller 停止异步，任何曾启用、未知或非空外部 controller 的实际
  apply 都在本进程永久撤销动态资料资格，不强迫重启或改变 controller。
- D2 在未注册的 Go helper 中复用实际现有 selected-leaf 读取/格式化及两次
  验证，基于固定 Compatible GLOBAL 目录、已加载 owner、实际 provider 指针/
  version、ready/path generation；仅变化时投影不超过4096、总名称256KiB，
  同版本复用缓存。严格拒绝已知超限、旧回执、非真实 provider、歧义、旧 owner。
  二次确认一次性消费回执，失败只静态回退，不更改连接或选路。
- 实测固定源和已有诊断 patch：目标 tunnel 13/13、config 7/7，普通与 race
  各通过；完整 config 203项、tunnel 84项通过。实际解析 InlineProvider 的
  synthetic registry/lock fixture 在清理时恢复原 registry/mode/owner，又以
  原正常失效函数清理测量代次。未调用 Hub.ApplyConfig、真实 controller/TUN 或外部端点。
- 上线前仍要确认所有 real mode/registry 变更归同一锁（或真实原子快照），
  上游数据面既有非原子 selected 变化并非本离线测试解决的问题。service
  readiness 必须来自 StatusProvider 的真实前后确认。未注册 JNI/Binder/UI；
  真实设备的并发/内存/耗电待验证，不称动态目录已完成生产接线。
