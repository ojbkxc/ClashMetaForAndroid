package com.github.kr328.clash.common.log

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import java.util.concurrent.CancellationException

/** Stable bounded stage IDs. Every value records an observed API boundary, not
 * a claim that a remote connection works or that every native resource closed. */
enum class TunDiagnosticStage(val code: Int, val text: String, val level: D.Level = D.Level.INFO) {
    RUNTIME_ENTERED(1, "进入 VPN 运行流程"),
    ESTABLISH_STARTED(2, "请求系统建立 VPN"),
    DESCRIPTOR_RETURNED(3, "系统返回 VPN 描述符"),
    ESTABLISH_REJECTED(4, "系统未返回 VPN 描述符", D.Level.WARNING),
    ESTABLISH_SECURITY_EXCEPTION(5, "建立 VPN 时系统访问检查异常", D.Level.ERROR),
    ESTABLISH_EXCEPTION(6, "建立 VPN 时发生异常", D.Level.ERROR),
    ATTACH_STARTED(7, "调用核心接管 VPN"),
    ATTACH_RETURNED(8, "核心接管调用成功返回（配置未必就绪）"),
    ATTACH_EXCEPTION(9, "核心接管调用异常", D.Level.ERROR),
    CLEANUP_STARTED(10, "开始执行 VPN 清理调用"),
    CLEANUP_RETURNED(11, "VPN 清理调用已返回（未验证全部资源释放）"),
    CLEANUP_EXCEPTION(12, "VPN 清理调用异常", D.Level.ERROR),
    REVOKE_CALLBACK(13, "收到系统 VPN 授权撤销回调", D.Level.WARNING),
    OWNER_REJECTED(14, "当前服务未取得本地运行所有权", D.Level.WARNING),
    LOOPBACK_UNAVAILABLE(15, "可选本机 HTTP 代理监听不可用", D.Level.WARNING),
    PREPARE_NO_UI(16, "系统当前无需 VPN 授权弹窗"),
    PREPARE_EXCEPTION(17, "系统 VPN 授权检查异常", D.Level.ERROR),
    PERMISSION_RESULT_UNCONFIRMED(18, "授权界面未返回确认结果", D.Level.WARNING),
    FOREGROUND_REQUEST_RETURNED(19, "前台服务启动请求已返回（不代表已连接）"),
    FOREGROUND_REQUEST_EXCEPTION(20, "前台服务启动请求异常", D.Level.ERROR),
    RUNTIME_EXCEPTION(21, "VPN 运行异常（具体阶段见前序日志）", D.Level.ERROR),
    STOP_BROADCAST_RECEIVED(22, "VPN 服务收到停止请求"),
    RUST_DUP_STARTED(23, "Rust 开始复制 VPN 描述符"),
    RUST_DUP_RETURNED(24, "Rust 已复制 VPN 描述符"),
    RUST_DUP_EXCEPTION(25, "Rust 复制 VPN 描述符异常", D.Level.ERROR),
    RUST_JNI_ATTACH_STARTED(26, "调用 Rust 原生接管 VPN"),
    RUST_JNI_ATTACH_ZERO(27, "Rust 原生接管返回成功（未验证数据转发）"),
    RUST_JNI_ATTACH_NONZERO(28, "Rust 原生接管返回失败", D.Level.ERROR),
    RUST_JNI_ATTACH_EXCEPTION(29, "Rust 原生接管调用异常", D.Level.ERROR);

    fun record() = D.record(D.Source.TUN, D.Event.TUN_STAGE, level, code)

    companion object {
        fun fromCode(code: Int?): TunDiagnosticStage? = values().firstOrNull { it.code == code }
        fun textFor(code: Int?): String = fromCode(code)?.text ?: "VPN 阶段未知"
    }
}

/** Preserve the original result/exception; cancellation is ordinary teardown. */
inline fun <T : Any> traceTunEstablish(
    emit: (TunDiagnosticStage) -> Unit = { it.record() },
    establish: () -> T?,
): T? {
    emit(TunDiagnosticStage.ESTABLISH_STARTED)
    val descriptor = try {
        establish()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (security: SecurityException) {
        emit(TunDiagnosticStage.ESTABLISH_SECURITY_EXCEPTION)
        throw security
    } catch (error: Exception) {
        emit(TunDiagnosticStage.ESTABLISH_EXCEPTION)
        throw error
    }
    emit(if (descriptor == null) TunDiagnosticStage.ESTABLISH_REJECTED else TunDiagnosticStage.DESCRIPTOR_RETURNED)
    return descriptor
}

inline fun <T> traceTunOperation(
    started: TunDiagnosticStage?,
    returned: TunDiagnosticStage,
    failed: TunDiagnosticStage,
    emit: (TunDiagnosticStage) -> Unit = { it.record() },
    action: () -> T,
): T {
    started?.let(emit)
    val result = try {
        action()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        emit(failed)
        throw error
    }
    emit(returned)
    return result
}


/** A native return code and a thrown exception are distinct observations.
 * Never serialize the code, descriptor, callback or exception text. */
inline fun traceRustTunNativeAttach(
    emit: (TunDiagnosticStage) -> Unit = { it.record() },
    action: () -> Int,
): Int {
    emit(TunDiagnosticStage.RUST_JNI_ATTACH_STARTED)
    val result = try {
        action()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: LinkageError) {
        emit(TunDiagnosticStage.RUST_JNI_ATTACH_EXCEPTION)
        throw error
    } catch (error: Exception) {
        emit(TunDiagnosticStage.RUST_JNI_ATTACH_EXCEPTION)
        throw error
    }
    emit(if (result == 0) TunDiagnosticStage.RUST_JNI_ATTACH_ZERO else TunDiagnosticStage.RUST_JNI_ATTACH_NONZERO)
    return result
}
