package com.github.kr328.clash

import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.util.PurposePendingReads
import com.github.kr328.clash.util.PurposeSaveResult
import com.github.kr328.clash.util.canSubmitPurposeChoice
import com.github.kr328.clash.util.classifyPurposeSave
import org.junit.Assert.*
import org.junit.Test

class LocalPurposeOperationStateTest {
    private val host = "website:example.com"
    private val before = LocalPurposeRoutes("profile", "revision-1", "generation",
        mapOf(LocalPurposeKind.Google to "existing"), listOf("route", "existing"), LocalPurposeStatus.Applied)

    @Test fun exactWebsiteSaveIsRecognizedFromBothDirectAndQueryOnlyReceipts() {
        val saved = before.copy(revision = "revision-2", customRoutes = mapOf(host to "route"),
            status = LocalPurposeStatus.Pending)
        for (direct in listOf(true, false)) {
            assertEquals(PurposeSaveResult.Saved, classifyPurposeSave(before, saved, host, "route", direct))
            assertEquals(PurposeSaveResult.Saved, classifyPurposeSave(before,
                saved.copy(status = LocalPurposeStatus.Applied), host, "route", direct))
            // Persistence can be confirmed even if the runtime requires re-selection.
            assertEquals(PurposeSaveResult.Saved, classifyPurposeSave(before,
                saved.copy(status = LocalPurposeStatus.Invalid), host, "route", direct))
        }
    }

    @Test fun unknownWriteIsNeverReportedAsARejectionOrSuccessWithoutMatchingEvidence() {
        assertEquals(PurposeSaveResult.Unverified, classifyPurposeSave(before, null, host, "route", false))
        assertEquals(PurposeSaveResult.Unverified, classifyPurposeSave(before, before, host, "route", false))
        assertEquals(PurposeSaveResult.Unverified, classifyPurposeSave(before,
            before.copy(status = LocalPurposeStatus.Unavailable), host, "route", false))
        assertEquals(PurposeSaveResult.Rejected, classifyPurposeSave(before,
            before.copy(status = LocalPurposeStatus.Failed), host, "route", true))
    }

    @Test fun unsupportedRefreshCannotSubmitOrAcknowledgeQueuedWrites() {
        val disabled = before.copy(status = LocalPurposeStatus.Unsupported)
        assertFalse(canSubmitPurposeChoice(before, disabled, host, "route"))
        assertFalse(canSubmitPurposeChoice(before, disabled, "google", ""))
        val apparent = disabled.copy(revision = "next", customRoutes = mapOf(host to "route"))
        assertEquals(PurposeSaveResult.Rejected, classifyPurposeSave(before, apparent, host, "route", true))
        assertEquals(PurposeSaveResult.Unverified, classifyPurposeSave(before, apparent, host, "route", false))
        assertNull(PurposePendingReads().token(disabled))
    }

    @Test fun profileChangeOrDifferentRuleMapCannotAcknowledgeAnEdit() {
        val saved = before.copy(revision = "revision-2", customRoutes = mapOf(host to "route"))
        for (different in listOf(saved.copy(profileId = "other"),
            saved.copy(generation = "updated"), saved.copy(routes = emptyMap()),
            saved.copy(customRoutes = emptyMap()))) {
            assertEquals(PurposeSaveResult.Conflict, classifyPurposeSave(before, different, host, "route", true))
        }
    }

    @Test fun repeatedTapStalePickerAndLostSelectableGroupCannotAuthorizeSecondWrite() {
        assertTrue(canSubmitPurposeChoice(before, before, host, "route"))
        assertFalse(canSubmitPurposeChoice(before, null, host, "route"))
        assertFalse(canSubmitPurposeChoice(before, before.copy(profileId = "other"), host, "route"))
        assertFalse(canSubmitPurposeChoice(before, before.copy(selectableGroups = listOf("existing")), host, "route"))
        assertFalse(canSubmitPurposeChoice(before,
            before.copy(revision = "revision-2", customRoutes = mapOf(host to "route")), host, "route"))
        assertFalse(canSubmitPurposeChoice(before, before.copy(routes = emptyMap()), host, "route"))
    }

    @Test fun restoreLeavesOtherRulesAndOnlyExplicitFullResetClearsAll() {
        val configured = before.copy(customRoutes = mapOf(host to "route"))
        val restoreWebsite = configured.copy(revision = "revision-2", customRoutes = emptyMap(),
            status = LocalPurposeStatus.Pending)
        assertEquals(PurposeSaveResult.Saved, classifyPurposeSave(configured, restoreWebsite, host, "", true))
        assertEquals(PurposeSaveResult.Conflict, classifyPurposeSave(configured, restoreWebsite,
            LocalPurposeRoutes.RESET_ALL, "", true))
        assertEquals(PurposeSaveResult.Saved, classifyPurposeSave(configured,
            restoreWebsite.copy(routes = emptyMap()), LocalPurposeRoutes.RESET_ALL, "", true))
    }

    @Test fun unchangedInvalidTargetIsNotPretendedToBeSaved() {
        val invalid = before.copy(status = LocalPurposeStatus.Invalid)
        assertEquals(PurposeSaveResult.UnchangedInvalid, classifyPurposeSave(invalid, invalid,
            LocalPurposeKind.Google.wireName, "existing", true))
        assertEquals(PurposeSaveResult.Conflict, classifyPurposeSave(invalid, invalid,
            LocalPurposeKind.Google.wireName, "route", true))
    }

    @Test fun pendingFollowUpIsBoundedAndNewProfileRevisionGenerationResetTheBudget() {
        val budget = PurposePendingReads()
        val saved = before.copy(status = LocalPurposeStatus.Pending)
        assertEquals(listOf(900L, 2000L, 4000L, 8000L, null),
            (1..5).map { budget.nextDelay(saved) })
        assertNull(budget.nextDelay(saved.copy(status = LocalPurposeStatus.Applied)))
        assertEquals(900L, budget.nextDelay(saved))
        assertEquals(900L, budget.nextDelay(saved.copy(revision = "new-revision")))
        assertEquals(900L, budget.nextDelay(saved.copy(profileId = "new-profile")))
        assertEquals(900L, budget.nextDelay(saved.copy(generation = "new-generation")))
        assertNull(budget.nextDelay(saved.copy(generation = "")))
        budget.reset()
        assertEquals(900L, budget.nextDelay(saved))
    }
}
