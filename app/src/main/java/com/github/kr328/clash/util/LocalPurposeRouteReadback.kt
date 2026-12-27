package com.github.kr328.clash.util

import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import org.json.JSONObject

/** Strictly parse the service's opaque snapshot. A malformed reply never enables editing. */
fun parseLocalPurposeRoutes(json: String): LocalPurposeRoutes {
    val source = JSONObject(json)
    fun JSONObject.stringField(key: String): String = get(key) as? String ?: error("Invalid purpose readback")
    val entries = source.getJSONArray("routes")
    val routes = linkedMapOf<LocalPurposeKind, String>()
    for (i in 0 until entries.length()) {
        val objectValue = entries.getJSONObject(i)
        val purpose = LocalPurposeKind.fromWire(objectValue.stringField("purpose"))
            ?: error("Unknown purpose readback")
        require(purpose !in routes)
        routes[purpose] = objectValue.stringField("group")
    }
    val groups = source.getJSONArray("selectableGroups")
    val names = List(groups.length()) { i -> groups.get(i) as? String ?: error("Invalid purpose group") }
    require(names.none { it.isBlank() } && names.distinct().size == names.size)
    return LocalPurposeRoutes(
        profileId = source.stringField("profileId"),
        revision = source.stringField("revision"),
        generation = source.stringField("generation"),
        routes = routes,
        selectableGroups = names,
        status = LocalPurposeStatus.fromWire(source.stringField("status")) ?: LocalPurposeStatus.Unavailable,
    )
}
