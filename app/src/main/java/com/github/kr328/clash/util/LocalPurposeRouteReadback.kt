package com.github.kr328.clash.util

import com.github.kr328.clash.design.model.CustomWebsiteRoute
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import org.json.JSONObject

private fun validPurposeGroup(group: String): Boolean = group.isNotBlank() &&
    group.length <= 256 && group.toByteArray(Charsets.UTF_8).size <= 512 &&
    group.none { it.isISOControl() || it == ',' }

// Pure partition allows host JVM tests without Android's JSONObject stub.
internal fun partitionPurposeEntries(entries: List<Pair<String, String>>): Pair<Map<LocalPurposeKind, String>, Map<String, String>> {
    require(entries.size <= LocalPurposeKind.values().size + CustomWebsiteRoute.MAX_ROUTES)
    val builtIn = linkedMapOf<LocalPurposeKind, String>()
    val custom = linkedMapOf<String, String>()
    for ((id, group) in entries) {
        require(validPurposeGroup(group))
        val kind = LocalPurposeKind.fromWire(id)
        if (kind != null) {
            require(kind !in builtIn)
            builtIn[kind] = group
        } else {
            require(CustomWebsiteRoute.host(id) != null && id !in custom && custom.size < CustomWebsiteRoute.MAX_ROUTES)
            custom[id] = group
        }
    }
    return builtIn to custom
}

/** Strictly parse the service's opaque snapshot. A malformed reply never enables editing. */
fun parseLocalPurposeRoutes(json: String): LocalPurposeRoutes {
    val source = JSONObject(json)
    fun JSONObject.stringField(key: String): String = get(key) as? String ?: error("Invalid purpose readback")
    val entries = source.getJSONArray("routes")
    require(entries.length() <= LocalPurposeKind.values().size + CustomWebsiteRoute.MAX_ROUTES)
    val (routes, customRoutes) = partitionPurposeEntries(List(entries.length()) { i ->
        val row = entries.getJSONObject(i)
        row.stringField("purpose") to row.stringField("group")
    })
    val groups = source.getJSONArray("selectableGroups")
    val names = List(groups.length()) { i -> groups.get(i) as? String ?: error("Invalid purpose group") }
    require(names.all { it != "GLOBAL" && validPurposeGroup(it) } && names.distinct().size == names.size)
    val profileId = source.stringField("profileId")
    val revision = source.stringField("revision")
    val generation = source.stringField("generation")
    if (routes.isNotEmpty() || customRoutes.isNotEmpty() || names.isNotEmpty())
        require(profileId.isNotBlank() && revision.isNotBlank() && generation.isNotBlank())
    val status = LocalPurposeStatus.fromWire(source.stringField("status")) ?: LocalPurposeStatus.Unavailable
    require(status != LocalPurposeStatus.FollowSubscription || (routes.isEmpty() && customRoutes.isEmpty()))
    val failure = if (source.has("failure")) source.getInt("failure").takeIf { it in 1..11 } else null
    return LocalPurposeRoutes(profileId, revision, generation, routes, names, status, customRoutes, failure)
}
