package com.github.kr328.clash.design.model

/**
 * Read-only target index for one immutable server snapshot. It neither expands
 * the verified target list nor authorizes writes; the current CAS snapshot is
 * still checked at submission. Filter informational rows once per snapshot,
 * not once per service/row, and keep native group names and ordering intact.
 */
class LocalPurposeTargets(
    private val snapshot: LocalPurposeRoutes,
    private val restoreOnly: Boolean,
) {
    private val validReceipt = snapshot.hasRevision
    private val canRestore = snapshot.canRestore
    private val canEdit = !restoreOnly && snapshot.canEdit
    private val rawTargets = snapshot.selectableGroups.filter(String::isNotBlank).distinct()
    private val rawMembership = rawTargets.toHashSet()
    private val regular = rawTargets.filterNot(RouteSubscriptionHint::matches).toHashSet()

    val hasNewTarget: Boolean get() = canEdit && regular.isNotEmpty()
    val canAddWebsite: Boolean get() = hasNewTarget &&
        snapshot.customRoutes.size < CustomWebsiteRoute.MAX_ROUTES

    private data class Entry(val id: String, val saved: String, val hasCapacity: Boolean, val valid: Boolean)
    private var lastEntry: Entry? = null

    // The picker enumerates thousands of choices for one id. Repeated checks
    // should not parse its website id or scan a catalog on every option.
    private fun entry(id: String): Entry {
        lastEntry?.takeIf { it.id == id }?.let { return it }
        val kind = LocalPurposeKind.fromWire(id)
        val website = kind == null && CustomWebsiteRoute.host(id) != null
        return Entry(id,
            if (kind != null) snapshot.group(kind) else snapshot.customRoutes[id].orEmpty(),
            kind != null || id in snapshot.customRoutes || snapshot.customRoutes.size < CustomWebsiteRoute.MAX_ROUTES,
            kind != null || website,
        ).also { lastEntry = it }
    }

    fun state(id: String): LocalPurposeRouteState =
        LocalPurposeBrowse.state(snapshot, id, validReceipt) { it in rawMembership }

    /** Test actual actionable choices without walking all nodes per service. */
    fun canChoose(id: String): Boolean {
        val entry = entry(id)
        if (!entry.valid) return false
        val saved = entry.saved
        if (canRestore && saved.isNotEmpty()) return true
        if (!canEdit || !entry.hasCapacity) return false
        return regular.size > (if (saved in regular) 1 else 0) ||
            (snapshot.status == LocalPurposeStatus.Invalid && saved in rawMembership)
    }

    /** Retain an offered same-name saved target (even a sub hint), disabled if
     * no reconfirmation required. Missing saved targets are shown separately
     * by the caller; this list never fabricates a selectable target. */
    fun choices(id: String): List<String> {
        val entry = entry(id)
        if (!entry.valid) return emptyList()
        val saved = entry.saved
        return buildList {
            if (canRestore && saved.isNotEmpty()) add("")
            if (canEdit && entry.hasCapacity) {
                rawTargets.forEach { if (it == saved || it in regular) add(it) }
            }
        }
    }

    fun isSelectable(id: String, name: String): Boolean {
        val entry = entry(id)
        if (!entry.valid) return false
        val saved = entry.saved
        if (name.isEmpty()) return canRestore && saved.isNotEmpty()
        return canEdit && entry.hasCapacity &&
            (name in regular || (name == saved && name in rawMembership)) &&
            (name != saved || snapshot.status == LocalPurposeStatus.Invalid)
    }
}
