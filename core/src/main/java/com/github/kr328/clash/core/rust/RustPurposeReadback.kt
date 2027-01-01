package com.github.kr328.clash.core.rust

import kotlinx.serialization.json.*
import java.util.concurrent.TimeUnit

/** Compare actual authenticated controller outputs, never a constructed
 * receipt. Endpoint object identity retires all reads on stop/restart.
 * No raw responses, secrets or node names are logged by this verifier. */
internal class RustPurposeReadback(private val active: () -> RustControllerEndpoint?) {
    private val http = RustControlHttp(active)
    private val liveTypes = mapOf(
        "http" to "Http", "socks5" to "Socks5", "vless" to "Vless",
        "anytls" to "AnyTLS", "hysteria2" to "Hysteria2",
        "ss" to "Shadowsocks", "vmess" to "Vmess", "trojan" to "Trojan",
        "tuic" to "Tuic", "snell" to "Snell", "wireguard" to "WireGuard",
        "select" to "Selector",
    )

    fun verify(
        ep: RustControllerEndpoint, plan: RustPurposePlan, expectedMode: String? = null,
    ): String {
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(8_000)
        fun checkpoint(): Long {
            if (active() !== ep) controlError("engine_changed")
            if (Thread.currentThread().isInterrupted) controlError("interrupted")
            val remaining = TimeUnit.NANOSECONDS.toMillis(deadline - System.nanoTime())
            if (remaining <= 0) controlError("timeout")
            return remaining
        }
        fun request(path: String): JsonObject = http.request(ep, "GET", path,
            timeoutMillis = minOf(3_000, checkpoint()), checkpoint = { checkpoint() })
        val mode = str(request("/configs"), "mode") ?: mismatch()
        requireReceipt(mode in setOf("rule", "global") && (expectedMode == null || mode == expectedMode))

        val rules = request("/rules")["rules"] as? JsonArray ?: mismatch()
        requireReceipt(rules.size == plan.rules.size)
        for ((i, rule) in plan.rules.withIndex()) {
            val actual = rules[i] as? JsonObject ?: mismatch()
            val index = (actual["index"] as? JsonPrimitive)?.takeUnless { it.isString }?.intOrNull
            val extra = actual["extra"] as? JsonObject ?: mismatch()
            requireReceipt(index == i && str(actual,"type") == rule.type &&
                str(actual,"payload") == rule.payload && str(actual,"proxy") == rule.proxy &&
                extra["disabled"] == JsonPrimitive(false))
        }

        val proxies = request("/proxies")["proxies"] as? JsonObject ?: mismatch()
        requireReceipt(proxies.size in 1..16384)
        for ((name, target) in plan.targets) {
            val actual = proxies[name] as? JsonObject ?: mismatch()
            requireReceipt(str(actual, "name") == name && str(actual, "type") == liveTypes[target.type] &&
                str(actual, "provider-name") == "" && actual["hidden"] != JsonPrimitive(true))
            if (target.type == "select") {
                val members = actual["all"] as? JsonArray ?: mismatch()
                requireReceipt(members.size == target.members.size && members.map(::string) == target.members)
                val selected = str(actual, "now")
                requireReceipt(target.members.count { it == selected } == 1)
            } else {
                requireReceipt("all" !in actual)
            }
        }
        // Mode/instance must remain stable throughout the observation. The
        // serialized host profile-edit/lifecycle gates forbid independent
        // config mutation within this session; attach repeats it on both sides.
        requireReceipt(str(request("/configs"), "mode") == mode)
        checkpoint()
        return mode
    }

    private fun string(e: JsonElement?): String? =
        (e as? JsonPrimitive)?.takeIf { it.isString }?.content
    private fun str(o: JsonObject, key: String): String? = string(o[key])
    private fun requireReceipt(ok: Boolean) { if (!ok) mismatch() }
    private fun mismatch(): Nothing = controlError("purpose_receipt_mismatch")
}
