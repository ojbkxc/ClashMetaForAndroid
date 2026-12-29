package com.github.kr328.clash.service.route

import kotlinx.serialization.json.*

/** Runtime-only UID with validated persisted binding. Never serialized to disk. */
internal data class LocalAppRuntimeBinding(val binding: LocalAppBinding, val uid: Int)

/** Reject partial, duplicate, stale or merely optimistic native acknowledgments.
 * An individual explicitly invalid receipt is allowed without rejecting its siblings. */
internal fun verifyLocalAppReceipt(
    expectedRevision: String,
    attempted: List<LocalAppRuntimeBinding>,
    receipt: JsonObject?,
): Map<String, String>? {
    val app = receipt?.get("appPolicy") as? JsonObject ?: return null
    if (app["revision"] != JsonPrimitive(expectedRevision)) return null
    val rows = app["routes"] as? JsonArray ?: return null
    if (rows.size != attempted.size || rows.size > LocalAppPolicy.MAX_ROUTES) return null
    val expected = attempted.associateBy { it.binding.packageName }
    if (expected.size != attempted.size) return null
    val states = LinkedHashMap<String, String>()
    for (element in rows) {
        val row = element as? JsonObject ?: return null
        val pkg = (row["packageName"] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return null
        val attempt = expected[pkg] ?: return null
        val status = (row["status"] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return null
        if (row["uid"] != JsonPrimitive(attempt.uid) || row["group"] != JsonPrimitive(attempt.binding.group) ||
            row["fingerprint"] != JsonPrimitive(attempt.binding.fingerprint) ||
            status !in setOf("applied", "invalid", "inactive") || states.put(pkg, status) != null) return null
    }
    return states
}
