package com.github.kr328.clash.log

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.common.log.TunDiagnosticStage
import com.github.kr328.clash.common.log.ProfileLoadFailure
import java.util.Locale

/** Stable diagnostic code plus a short explanation. Filtering/export retains the code. */
object DiagnosticEventText {
    private fun networkType(code: Int?) = when (code) {
        1 -> "Wi-Fi"
        2 -> "移动网络"
        3 -> "以太网"
        else -> "未知网络类型"
    }

    fun describe(entry: D.Entry, locale: Locale = Locale.getDefault()): String {
        val code = "[${entry.source.name}] ${entry.event.name}"
        val numeric = entry.releaseTag?.let { " $it" }.orEmpty() + entry.detail?.let { " ($it)" }.orEmpty()
        val profileContext = if (entry.event == D.Event.PROFILE_FAILED && entry.source == D.Source.PROFILE)
            ProfileLoadFailure.fromDetail(entry.detail)?.let { " · " + it.diagnosticText }.orEmpty() else ""
        if (locale.language != "zh") return code + numeric + profileContext
        val label = when (entry.event) {
            D.Event.PROCESS_STARTED -> if (entry.detail == 1) "后台进程启动" else "应用进程启动"
            D.Event.SIGN_IN_STARTED -> "验证登录"
            D.Event.SIGN_IN_SUCCEEDED -> "登录验证成功"
            D.Event.SIGN_IN_FAILED -> "登录验证失败"
            D.Event.ACCOUNT_WEBVIEW_STATUS -> when (entry.detail) {
                1 -> "账户 WebView 安全功能可用"
                2 -> "账户面板绑定无效"
                3 -> "账户 WebView 不支持独立配置"
                4 -> "账户 WebView 不支持安全消息通道"
                5 -> "账户 WebView 隔离存储初始化失败"
                6 -> "账户 WebView 隔离初始化失败"
                7 -> "账户 WebView 安全消息注册失败"
                8 -> "账户 WebView 组件不可用"
                else -> "账户 WebView 状态未知"
            }
            D.Event.SIGN_OUT -> "退出登录"
            D.Event.PANEL_EVENT -> "面板响应 HTTP"
            D.Event.SUBSCRIPTION_REQUEST -> "请求订阅信息"
            D.Event.SUBSCRIPTION_UPDATED -> "订阅信息验证成功"
            D.Event.SUBSCRIPTION_FAILED -> when (entry.detail) {
                1 -> "订阅 API 返回网页而非 JSON"
                2 -> "订阅 API 响应格式无效"
                3 -> "尚未登录"
                4 -> "请求所属账号已变化"
                5 -> "订阅地址格式无效"
                else -> "订阅请求失败"
            }
            D.Event.PROFILE_IMPORT -> "配置导入完成"
            D.Event.PROFILE_UPDATE -> "配置更新完成"
            D.Event.PROFILE_DELETE -> "删除配置"
            D.Event.PROFILE_ACTIVATED -> "切换配置"
            D.Event.PROFILE_FAILED -> "配置加载或验证失败" + profileContext
            D.Event.PURPOSE_ROUTE_STAGE -> when (entry.detail) {
                1 -> "分流配置读取失败或无活动配置"
                2 -> "分流保存请求"
                3 -> "分流配置版本发生变化"
                4 -> "分流设置校验失败"
                5 -> "分流目标不再可选"
                6 -> "分流本地写入或回读失败"
                7 -> "分流本地保存已验证"
                8 -> "分流重载通知已发出"
                9 -> "分流已保存，重载通知失败"
                10 -> "分流补充规则加载完成"
                11 -> "分流补充规则加载失败"
                else -> "分流状态未知"
            }
            D.Event.PROFILE_SELECTION_STALE -> "历史节点已失效，保留订阅默认选择"
            D.Event.PROFILE_LOAD_SUPERSEDED -> "旧配置加载失败，按最新选择重试"
            D.Event.START_REQUEST -> "请求启动代理"
            D.Event.STOP_REQUEST -> "请求停止代理"
            D.Event.SERVICE_READY -> "代理配置已加载"
            D.Event.SERVICE_STOPPED -> if (entry.source == D.Source.TUN) "VPN 服务销毁通知（清理结果见阶段日志）" else "服务已停止"
            D.Event.SERVICE_FAILED -> "服务运行失败"
            D.Event.VPN_PERMISSION_REQUIRED -> "等待系统 VPN 授权"
            D.Event.TUN_STAGE -> TunDiagnosticStage.textFor(entry.detail)
            D.Event.NETWORK_PATH_CHANGED -> if (entry.detail == 1) "物理网络已切换或恢复" else "物理网络不可用"
            D.Event.DNS_CHANGED -> "DNS 地址数量变化"
            D.Event.NETWORK_OBSERVE_REGISTRATION -> when (entry.detail) {
                1 -> "已注册系统网络观察"
                0 -> "注册系统网络观察失败"
                else -> "系统网络观察状态未知"
            }
            D.Event.NETWORK_PATH_OBSERVED -> when (entry.detail) {
                1 -> "观测到选用的物理路径"
                0 -> "当前没有选用的物理路径（不代表已发生网络中断）"
                else -> "物理路径观测状态未知"
            }
            D.Event.NETWORK_PATH_VALIDATION_STATE -> "当前系统验证：${networkType(entry.detail?.div(10))}" +
                when (entry.detail?.rem(10)) {
                    2 -> " · 已验证"
                    1 -> " · 未验证"
                    else -> " · 状态未知"
                }
            D.Event.NETWORK_PATH_BLOCKED_STATE -> "当前系统网络访问：${networkType(entry.detail?.div(10))}" +
                when (entry.detail?.rem(10)) {
                    2 -> " · 受限"
                    1 -> " · 未受限"
                    else -> " · 状态未知"
                }
            D.Event.NETWORK_PATH_TYPE -> "当前物理网络：${networkType(entry.detail)}"
            D.Event.NETWORK_PATH_LOST -> "未找到可用物理路径"
            D.Event.NETWORK_PATH_RESTORED -> "物理路径恢复（两次观测间隔，秒；999 表示至少 999 秒）"
            D.Event.NETWORK_VALIDATION_CHANGED -> "系统网络验证：${networkType(entry.detail?.div(10))}" +
                when (entry.detail?.rem(10)) {
                    1 -> " · 已验证"
                    0 -> " · 未验证"
                    else -> " · 状态未知"
                }
            D.Event.NETWORK_BLOCKED_CHANGED -> "系统网络访问：${networkType(entry.detail?.div(10))}" +
                when (entry.detail?.rem(10)) {
                    1 -> " · 受限"
                    0 -> " · 限制解除"
                    else -> " · 状态未知"
                }
            D.Event.ROOT_REQUEST -> if (entry.detail == 1) "Root 已授权" else "Root 未授权"
            D.Event.ROOT_APPLY -> "Root 转发预检未通过"
            D.Event.ROOT_CLEANUP -> if (entry.detail == 1) "Root 规则清理已验证" else "Root 规则清理未确认"
            D.Event.UPDATE_PRIMARY_HTTP -> "官方最新版接口（HTTP；0 为异常）"
            D.Event.UPDATE_LIST_HTTP -> "官方发布列表（HTTP；0 为异常）"
            D.Event.UPDATE_BACKUP_HTTP -> "备用更新接口（HTTP；0 为异常）"
            D.Event.UPDATE_CHECK -> "检查更新"
            D.Event.UPDATE_CHECK_RESULT -> if (entry.detail == 1) "获取有效版本信息" else "未取得有效版本信息"
            D.Event.UPDATE_INSTALLED_BUILD -> "已安装构建号"
            D.Event.UPDATE_TARGET_BUILD -> if (entry.detail == null) "目标版本（构建号未提供）" else "检测到的目标版本与构建号"
            D.Event.UPDATE_DECISION -> when (entry.detail) {
                0 -> "无需更新（目标版本或构建号未更新）"
                1 -> "发现更高版本，需要更新"
                2 -> "更新已暂缓"
                else -> "无法确定是否有更新"
            }
            D.Event.UPDATE_PATH_RETRY -> when (entry.detail) {
                1 -> "代理服务状态变化，重新检查"
                2 -> "所选线路变化，重新检查"
                3 -> "物理网络变化，重新检查"
                else -> "配置或服务变化，重新检查"
            }
            D.Event.UPDATE_TRANSPORT_FAILURE -> when (entry.detail) {
                1 -> "更新连接超时"
                2 -> "更新域名解析失败"
                3 -> "更新连接失败"
                4 -> "更新 TLS 握手或校验失败"
                else -> "更新网络读写失败"
            }
            D.Event.UPDATE_CHECK_FAILED -> "更新接口请求或解析失败"
            D.Event.UPDATE_DIALOG_FAILED -> "更新弹窗创建或显示失败"
            D.Event.UPDATE_DIALOG_SHOWN -> "已显示更新弹窗"
            D.Event.UPDATE_DOWNLOAD_FAILED -> "更新包下载失败"
            D.Event.UPDATE_VERIFY_FAILED -> "更新包校验失败"
            D.Event.UPDATE_INSTALL_FAILED -> "系统安装器启动失败"
            D.Event.UPDATE_FAILED -> "更新检查或安装失败"
            D.Event.UPDATE_INSTALL -> "已打开系统安装器"
            D.Event.CRASH_DETECTED -> "应用异常（分类代码）"
            D.Event.CAPTURE_STARTED -> "核心实时记录开始"
            D.Event.CAPTURE_STOPPED -> "核心实时记录停止"
            D.Event.CAPTURE_FAILED -> "核心日志记录失败"
            D.Event.QUEUE_OVERFLOW -> "日志队列溢出，部分事件未保存"
        }
        return "$code · $label$numeric"
    }
}
