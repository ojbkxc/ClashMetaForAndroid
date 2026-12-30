# 首页历史流量排行交互与接线（待完整 Android 验收）

基线 ec4a04caf3e1c8121d8b82b0c0a3a7168dea34c1。依赖实际候选
`service/traffic/TrafficHistory.kt` 的不可变公开读取类型（内部存储/写入权保持
service internal）。本候选将展示模型接入 HomeTrafficRankingCard 及实际私有
`HomeTrafficHistoryPort`。仅在有效耐久 readAll 与 everRecorded 成立后显示三周期和
清除/刷新；无可信历史时现有实时/上次采样排行不变。待整批真实 Android CI 和设备
验证后才可判定功能可发布。不会显示虚假日/月数据。

## 实际交互约束

- 一份经已确认选中订阅/内核的单次 readAll 回执供三个时间段本地切换；默认今日。
  选择今日/本月/上月不发请求，不改数据。日期依据由存储权威固定的实际本地时区；
  跨日/未知时区不把旧相对日期冒充当前值。
- 第一次无已记录字节隐藏。曾实际记录后，任何空时间段、清除成功、采样暂时失败
  都保留卡片。空时间段说明“本周期暂无已记录流量”，不等同设备零流量；同日的
  临时失败保留上次已证值并标“上次统计”。可核验的曾记录标志决定卡壳，不由当前
  网络流量决定。清除不触碰订阅消费、余额或节点设置。
- 清除入口仅当有当前新鲜已证 receipt；必须展示“所有保留周期”的显式确认后，才向
  实际 service 发一次带 scope+dataEpoch+revision 的 CAS。用户确认后暂不展示
  可能已删除的旧行；未确认结果等待下一次独立 readAll，不自动重复清除。仅实际
  Cleared receipt、新时代、revision+1、保留 marker 和整份已确认空投影完成。

- 现有活跃连接入口始终是独立受控的现场能力，历史内容/选择某周期并不证明实时
  VPN就绪。断开或不确定时禁用；当前已确认实时范围时才允许点击。
- 候选在现 HomeTrafficRankingCard 标题处复用 HomeAdaptiveSummaryRow：左侧标题与
  “仅统计已记录流量”，右侧“活跃连接”和“清除”各至少48dp触控，狭窄大字号自动
  换到下一行；其下三个等权分段为今日/本月/上月，再复用应用/网站/节点分段、
  现有展开/收起与列表。按钮和分段文字可换行，不压缩字体。状态使用主题辅助
  色，TalkBack读出选中/禁用状态，清除确认复用系统对话框；无更多后台定时器。
- 使用真实 period DTO 的三维独立归属，不将应用+网站+节点相加。最多18个实名、
  一个未知和一个其他，其他含有实际测量且被聚合的尾部行；各维上传/下载守恒。
  过期作用域、修订倒退、不一致金额/日期/时期范围均不能覆盖已确认数据。

## 验证

Host test `tools/fixtures/HomeTrafficHistoryPresentationTest.kt` 同次编译实际
`TrafficHistory.kt`、`ActiveConnectionDetails.kt`、本展示模型和 JUnit fixture。
测试实际候选 TrafficHistoryStore 的合成内存原子 blob、真实 readAll/clear CAS，
不是自造 UI 成功回执；负例额外构造内部 DTO 验证拒收。测试依赖未合并的 service
候选，不能把候选文件单独应用到未包含该 DTO 的 main。真实 Binder 传输、Android
卡片渲染、深浅色/字号/小屏实测、混淆、升级与真实设备仍需完成后才接通。

可复验的主机命令（Kotlin 2.1.0、JUnit4/Hamcrest、Kotlin stdlib 在本地 classpath；
在同一编译模块内才可构造 authority 的内部合成测试数据）：

```sh
kotlinc -cp "$JUNIT:$HAMCREST" \
  core/src/main/java/com/github/kr328/clash/core/model/ActiveConnectionDetails.kt \
  service/src/main/java/com/github/kr328/clash/service/traffic/TrafficHistory.kt \
  design/src/main/java/com/github/kr328/clash/design/model/HomeTrafficHistoryPresentation.kt \
  tools/fixtures/HomeTrafficHistoryPresentationTest.kt \
  -d history-ui-tests.jar
java -cp "history-ui-tests.jar:$KOTLIN_STDLIB:$JUNIT:$HAMCREST" \
  org.junit.runner.JUnitCore com.github.kr328.clash.design.model.HomeTrafficHistoryPresentationTest
```

另单独编译实际 authority jar 后，只使用其公开只读接口编译 design model（无需 friend
path）。已主机验证10项合成用例，实际 Android 生产 minSdk 21，日期使用
GregorianCalendar/TimeZone，不引入 API 26 才有的 java.time。


## 首页卡片追加候选

本次仅新增 typed port 与 UI glue，未改 store/IPC/producer/订阅或签名。Port 的读取
和清除各是一次有界调用，不使用会自动重试 DeadObject 的 withClash；明确不实现
隐式兜底 provider。实际 transport 接线采用确定的单一 private manager 与
TrafficHistoryWire 生成 codec；原有 foreground ranking 同一 cadence 开启明确的 source
view nonce，离开/切profile/manager变化退役。未取得 readAll + everRecorded，periodSelector 与 historyAction
始终 GONE；已记录周期不混入实时流量。同选中 profile 的 live 0 字节成功回执也能在
历史卡打开真实连接详情，断开/未知/切profile不能打开。没有新后台 timer。通过前台
profile事件、已有rank cadence最多30秒一次本地 history read，以及前台系统日期时间
变更事件刷新日历；清除调用排空后再独立 readAll。实际设备未测试。

本次 42/42 原有+新增主机 UI 接线/几何/资源测试、10/10 authority-backed model fixture
均通过。实际 Card 与 HomeAdaptiveSummaryRow 也用真实 Android API jar、真实
authority/model/coroutines classpath 完成 Kotlin 类型检查；Google Maven 依赖无法下载，
该局部检查仅为 Material/AndroidX UI 类型提供 compile-only stub，不等价于完整
Android Gradle 构建或设备渲染。API 21 兼容：AndroidX core 1.8不依赖更新版本 registerReceiver，
采用平台33守卫；前台注销时撤销历史读取/清除本地回执。


## 实际来源接线增量

已绑定实际 IClashManager 的 open/closeTrafficHistoryView、queryTrafficHistory、
clearTrafficHistory、queryActiveTrafficRankingWithHistory 方法，经 bounded
TrafficHistoryWire decode；独立普通排行仅在成功尝试 open 被拒绝且当前 manager/epoch
仍有效时调用一次。history-aware 真实采样一旦尝试，失败或 null 后不得再次采样另一路。
open 飞行中退役时等待该调用 drain 后关闭其原 manager/随机 nonce，避免先close后open
遗留；已开 nonce 退出、切profile、manager替换时直接在原 handle 尽力关闭，不重新绑定。
清除明确核验 expectedEverRecorded=true，结束后另一次本地读回，未知状态不重发。
历史 service:id 仅用现有 LocalPurposeKind 对应的同一完整本地化名称资源，无技术前缀
或重复猜测映射，对未知ID使用未知网站标签。

实接主机验证 50/50（42 原 UI/模型/接线与新增8项实际协程窄 manager gate fixture）
通过。采用实际最终 TrafficHistory.kt + PurposeDomainCatalog + TrafficHistoryWire 生成
serializer 与从实际 IClashManager 提取的准确方法签名完成 app adapter 编译；应用
Remote/Global 基础绑定使用 compile-only stub，不能代替真实 KAIDL/Gradle/设备。
