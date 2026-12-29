package com.github.kr328.clash.design.model

/** A service receipt, never editable local UI state. */
data class LocalAppRoute(val packageName: String, val group: String, val status: String)
data class LocalAppRoutes(
    val profileId: String,
    val revision: String,
    val generation: String,
    val status: String,
    val routes: List<LocalAppRoute>,
    val selectableGroups: List<String>,
    val canEdit: Boolean,
    val canRestore: Boolean,
) {
    fun sameVersion(other: LocalAppRoutes) = profileId == other.profileId &&
        revision == other.revision && generation == other.generation

    fun group(packageName: String) = routes.firstOrNull { it.packageName == packageName }?.group.orEmpty()

    fun verifiesEdit(next: LocalAppRoutes, packageName: String, group: String, reset: Boolean): Boolean {
        if (next.profileId != profileId || next.generation != generation ||
            next.status !in setOf("ready", "pending", "invalid")) return false
        val expected = routes.associate { it.packageName to it.group }.toMutableMap()
        if (reset) expected.clear()
        else if (group.isEmpty()) expected.remove(packageName)
        else expected[packageName] = group
        return next.routes.associate { it.packageName to it.group } == expected
    }
}

data class LocalAppItem(val packageName: String, val label: String, val eligible: Boolean, val installed: Boolean = true)
