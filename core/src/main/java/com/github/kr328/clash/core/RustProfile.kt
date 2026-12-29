package com.github.kr328.clash.core

import com.github.kr328.clash.common.Global
import com.github.kr328.clash.core.bridge.Bridge
import com.github.kr328.clash.core.rust.RustEngineRuntime
import kotlinx.serialization.json.*
import java.io.File

/** Only explicitly equivalent configurations enter the preview data plane. No profile is rewritten. */
internal object RustProfile {
    fun read(dir: File): String {
        val prepared = try { Bridge.nativeRustProfileCheck(dir.absolutePath) }
            catch (_: LinkageError) { throw IllegalStateException("subscription:rust:core") }
        // The success value is sensitive; only fixed messages may leave this method.
        require(prepared.startsWith("ok:")) {
            when (prepared) {
                "credentials", "reality" -> "subscription:rust:credentials"
                "protocol", "node_options" -> "subscription:rust:protocol"
                "rules", "groups" -> "subscription:rust:rules"
                "profile_options", "mode" -> "subscription:rust:options"
                else -> "subscription:rust:format"
            }
        }
        return prepared.substring(3).also {
            val valid = try { RustEngineRuntime.validate(it) }
                catch (_: Exception) { throw IllegalStateException("subscription:rust:core") }
            check(valid) { "subscription:rust:format" }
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
