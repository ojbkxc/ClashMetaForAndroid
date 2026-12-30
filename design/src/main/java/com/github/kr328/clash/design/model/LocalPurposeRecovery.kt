package com.github.kr328.clash.design.model

/** Offline recovery is clear-only, one explicit compare-and-set at a time. */
object LocalPurposeRecovery {
    enum class Outcome { ClearedOne, Restored, Conflict, Unconfirmed }

    fun canClear(snapshot: LocalPurposeRoutes, purpose: LocalPurposeKind, group: String, offline: Boolean): Boolean =
        canClear(snapshot, purpose.wireName, group, offline)

    fun canClear(snapshot: LocalPurposeRoutes, purposeId: String, group: String, offline: Boolean): Boolean =
        offline && group.isEmpty() && snapshot.group(purposeId).isNotEmpty() &&
            snapshot.canRestore && snapshot.canChange(purposeId, "")

    fun outcome(before: LocalPurposeRoutes, purpose: LocalPurposeKind, after: LocalPurposeRoutes): Outcome =
        outcome(before, purpose.wireName, after)

    fun outcome(before: LocalPurposeRoutes, purposeId: String, after: LocalPurposeRoutes): Outcome {
        if (after.status == LocalPurposeStatus.Conflict ||
            (after.profileId.isNotBlank() && before.profileId != after.profileId) ||
            (after.generation.isNotBlank() && before.generation != after.generation)) return Outcome.Conflict
        if (after.status in setOf(LocalPurposeStatus.Unavailable, LocalPurposeStatus.Failed,
                LocalPurposeStatus.Unsupported) ||
            !canClear(before, purposeId, "", offline = true) ||
            after.profileId != before.profileId || after.generation != before.generation ||
            after.revision.isBlank() || after.revision == before.revision) return Outcome.Unconfirmed
        // Neither a missing field nor clearing an unrelated setting counts as
        // proof. Require the entire authoritative configured map to match.
        val kind = LocalPurposeKind.fromWire(purposeId)
        val expectedRoutes = if (kind != null) before.routes - kind else before.routes
        val expectedCustom = if (kind == null) before.customRoutes - purposeId else before.customRoutes
        if (after.routes != expectedRoutes || after.customRoutes != expectedCustom) return Outcome.Unconfirmed
        val empty = after.routes.isEmpty() && after.customRoutes.isEmpty()
        if (!empty && after.status == LocalPurposeStatus.FollowSubscription) return Outcome.Unconfirmed
        return if (empty) {
            if (after.status == LocalPurposeStatus.FollowSubscription) Outcome.Restored else Outcome.Unconfirmed
        } else Outcome.ClearedOne
    }
}
