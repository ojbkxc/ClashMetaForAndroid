package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.common.log.ProfileLoadFailure
import com.github.kr328.clash.common.log.ProfileLoadStage as S
import com.github.kr328.clash.common.log.ProfileFailureReason as R
import com.github.kr328.clash.log.DiagnosticEventText
import com.github.kr328.clash.log.DiagnosticNetworkSummary
import java.util.Locale
import org.junit.Assert.*
import org.junit.Test

class ProfileFailureSummaryTest {
    private fun row(context: ProfileLoadFailure?) =
        D.Entry(1L, D.Source.PROFILE, D.Level.ERROR, D.Event.PROFILE_FAILED, context?.detail)

    @Test fun summarySeparatesObservedStageAndReasonWithoutDoubleCounting() {
        val a = ProfileLoadFailure(S.RUST_POLICY_NATIVE_PREPARE, R.UNKNOWN)
        val b = ProfileLoadFailure(S.RUST_START_WITH_PURPOSE, R.DNS_NAMESERVER)
        val text = DiagnosticNetworkSummary(listOf(row(a), row(a), row(b), row(null),
            row(b).copy(source = D.Source.NETWORK))).journalLines().joinToString("\n")
        assertTrue(text.contains("# PROFILE: failed_events=4;"))
        assertTrue(text.contains("# PROFILE_FAILURE_CONTEXT: unknown=1 omitted_contexts=0"))
        assertTrue(text.contains("stage=RUST_POLICY_NATIVE_PREPARE reason=UNKNOWN count=2"))
        assertTrue(text.contains("stage=RUST_START_WITH_PURPOSE reason=DNS_NAMESERVER count=1"))
        assertTrue(text.contains("not parser lines or remote cause"))
        for (locale in listOf(Locale.CHINESE, Locale.ENGLISH)) {
            assertTrue(DiagnosticEventText.describe(row(b), locale).contains(b.diagnosticText))
            assertFalse(DiagnosticEventText.describe(row(null), locale).contains("stage="))
        }
    }

    @Test fun summaryCapsContextGroupsAndClearlyReportsOmissions() {
        val contexts = S.values().map { row(ProfileLoadFailure(it,R.UNKNOWN)) }
        val text = DiagnosticNetworkSummary(contexts).journalLines().joinToString("\n")
        assertTrue(text.contains("# PROFILE: failed_events=" + contexts.size + ";"))
        assertTrue(text.contains("omitted_contexts=" + (contexts.size - 12)))
        assertEquals(12, Regex("stage=").findAll(text).count())
    }
}
