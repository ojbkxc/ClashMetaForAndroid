package com.github.kr328.clash.util

import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus

/** A single write can have a confirmed persistence result, a definite rejection,
 * or an unreadable/ambiguous result. Never replay it to resolve uncertainty. */
internal enum class PurposeSaveResult { Saved, Rejected, UnchangedInvalid, Conflict, Unverified }

internal fun classifyPurposeSave(
    before: LocalPurposeRoutes,
    observed: LocalPurposeRoutes?,
    purpose: String,
    group: String,
    directReply: Boolean,
): PurposeSaveResult {
    if (observed == null) return PurposeSaveResult.Unverified
    if (observed.status in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict,
            LocalPurposeStatus.Unavailable, LocalPurposeStatus.Unsupported)) return if (directReply) PurposeSaveResult.Rejected
        else PurposeSaveResult.Unverified
    if (observed.acknowledges(before, purpose, group)) return PurposeSaveResult.Saved
    if (observed.status == LocalPurposeStatus.Invalid && observed.sameRevision(before) &&
        observed.routes == before.routes && observed.customRoutes == before.customRoutes &&
        group.isNotEmpty() && before.group(purpose) == group)
        return PurposeSaveResult.UnchangedInvalid
    if (!directReply && observed.sameRevision(before)) return PurposeSaveResult.Unverified
    return PurposeSaveResult.Conflict
}

/** A queued choice is tied to the exact policy and must still be selectable. */
internal fun canSubmitPurposeChoice(
    before: LocalPurposeRoutes, latest: LocalPurposeRoutes?, purpose: String, group: String,
): Boolean = latest != null && latest.sameRevision(before) &&
    latest.routes == before.routes && latest.customRoutes == before.customRoutes &&
    before.canChange(purpose, group) && latest.canChange(purpose, group)

/** Bounded read-only follow-up after a pending persistence receipt. A status
 * event or an explicit refresh can provide a newer result at any time. */
internal class PurposePendingReads {
    data class Identity(val profile: String, val revision: String, val generation: String)
    private var identity: Identity? = null
    private var attempt = 0

    fun reset() { identity = null; attempt = 0 }

    fun token(snapshot: LocalPurposeRoutes?): Identity? = snapshot?.takeIf {
        it.status == LocalPurposeStatus.Pending &&
            it.profileId.isNotBlank() && it.revision.isNotBlank() && it.generation.isNotBlank()
    }?.let { Identity(it.profileId, it.revision, it.generation) }

    fun nextDelay(snapshot: LocalPurposeRoutes?): Long? {
        val token = token(snapshot)
        if (token == null) {
            reset()
            return null
        }
        if (identity != token) {
            identity = token
            attempt = 0
        }
        return delays.getOrNull(attempt)?.also { attempt++ }
    }

    private companion object {
        val delays = listOf(900L, 2000L, 4000L, 8000L)
    }
}
