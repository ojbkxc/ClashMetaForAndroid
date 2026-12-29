package com.github.kr328.clash.core

import com.github.kr328.clash.common.Global
import com.github.kr328.clash.core.bridge.Bridge
import com.github.kr328.clash.core.rust.RustEngineRuntime
import kotlinx.serialization.json.*
import java.io.File

/** Only explicitly equivalent configurations enter the preview data plane. No profile is rewritten. */
internal object RustProfile {
    fun read(dir: File): String {
        val prepared = Bridge.nativeRustProfileCheck(dir.absolutePath)
        // The success value is sensitive; only fixed messages may leave this method.
        require(prepared.startsWith("ok:")) {
            when (prepared) {
                "credentials", "reality" -> "Rust 版：节点认证或 REALITY 参数不完整"
                "protocol", "node_options" -> "Rust 版暂不支持此节点协议或参数，请使用原内核"
                "rules", "groups" -> "Rust 版暂不支持此分组或规则；原配置未修改"
                "profile_options" -> "Rust 版暂不支持此配置中的 DNS、提供方或其他高级选项；原配置未修改"
                else -> "Rust 版无法读取或验证该配置；原配置未修改"
            }
        }
        return prepared.substring(3).also {
            check(RustEngineRuntime.validate(it)) { "Rust 内核未通过配置校验；原配置未修改" }
        }
    }

    internal fun checkedMode(raw: String): String {
        val obj = runCatching { Json.parseToJsonElement(raw).jsonObject }.getOrNull()
        require(obj != null && obj.keys.all { it == "mode" }) { "Rust 版暂不支持当前覆写；原设置未修改" }
        if ("mode" !in obj) return ""
        val mode = (obj["mode"] as? JsonPrimitive)?.takeIf { it.isString }?.content
        require(mode == "rule" || mode == "global") { "Rust 版暂不支持此模式" }
        return mode!!
    }

    fun mode(): String {
        val file = Global.application.filesDir.resolve("clash/override.json")
        val persist = if (file.exists()) {
            check(file.isFile && file.length() <= 65536) { "Rust 版无法验证已保存的覆写" }
            checkedMode(file.readText())
        } else ""
        val session = checkedMode(Bridge.nativeReadOverride(Clash.OverrideSlot.Session.ordinal))
        return session.ifEmpty { persist }
    }
}
