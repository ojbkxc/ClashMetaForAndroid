package com.github.kr328.clash.design.model

/** Offline recovery is clear-only, one explicit compare-and-set at a time. */
object LocalPurposeRecovery {
    enum class Outcome { ClearedOne, Restored, Conflict, Unconfirmed }

    fun canClear(snapshot: LocalPurposeRoutes, purpose: LocalPurposeKind, group: String, offline: Boolean): Boolean =
        offline && group.isEmpty() && snapshot.group(purpose).isNotEmpty() &&
            snapshot.canRestore && snapshot.canChange(purpose, "")

    fun outcome(before: LocalPurposeRoutes, purpose: LocalPurposeKind, after: LocalPurposeRoutes): Outcome {
        if (after.status == LocalPurposeStatus.Conflict ||
            (after.profileId.isNotBlank() && before.profileId != after.profileId) ||
            (after.generation.isNotBlank() && before.generation != after.generation)) return Outcome.Conflict
        if (after.status in setOf(LocalPurposeStatus.Unavailable, LocalPurposeStatus.Failed) ||
            !canClear(before, purpose, "", offline = true) ||
            after.profileId != before.profileId || after.generation != before.generation ||
            after.revision.isBlank() || after.revision == before.revision) return Outcome.Unconfirmed
        // Neither a missing field nor clearing an unrelated setting counts as
        // proof. Require the entire authoritative configured map to match.
        if (after.routes != before.routes - purpose) return Outcome.Unconfirmed
        if (after.routes.isNotEmpty() && after.status == LocalPurposeStatus.FollowSubscription) return Outcome.Unconfirmed
        return if (after.routes.isEmpty()) {
            if (after.status == LocalPurposeStatus.FollowSubscription) Outcome.Restored else Outcome.Unconfirmed
        } else Outcome.ClearedOne
    }
}
