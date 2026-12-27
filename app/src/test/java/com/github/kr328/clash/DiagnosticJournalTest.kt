package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.log.DiagnosticEventText
import java.util.Locale
import org.junit.Assert.*
import org.junit.Test

class DiagnosticJournalTest {
    @Test fun entryRoundTripWithoutFreeTextAndRejectsMalformedOrUntrustedFields() {
        val valid = D.Entry(123L, D.Source.SUBSCRIPTION, D.Level.WARNING, D.Event.PANEL_EVENT, 403)
        assertEquals(valid, D.Entry.parse(valid.line()))
        val noDetail = D.Entry(12L, D.Source.APP, D.Level.INFO, D.Event.PROCESS_STARTED)
        assertEquals(noDetail, D.Entry.parse(noDetail.line()))
        assertNull(D.Entry.parse("123|https://secret.invalid|INFO|PROCESS_STARTED|"))
        assertNull(D.Entry.parse("123|APP|INFO|unknown|"))
        assertNull(D.Entry.parse("123|APP|INFO|PROCESS_STARTED|secret"))
        assertNull(D.Entry.parse("123|APP|INFO|PROCESS_STARTED|1000"))
        assertNull(D.Entry.parse("123|APP|INFO|PROCESS_STARTED"))
    }

    @Test fun managedCaptureNamesCannotMatchLegacyOrTraversal() {
        val generated = LogFile.generateManaged(9876L, 2)
        assertTrue(LogFile.isManaged(generated.fileName))
        assertEquals(generated, LogFile.parseFromFileName(generated.fileName))
        assertFalse(LogFile.isManaged("clash-123.log"))
        assertFalse(LogFile.isManaged("../" + generated.fileName))
        assertNull(LogFile.parseFromFileName("clash-capture-123-2xlog"))
    }

    @Test fun chineseExplanationPreservesStableSourceAndTruthfulOutcome() {
        val entry = D.Entry(12L, D.Source.ROOT, D.Level.WARNING, D.Event.ROOT_CLEANUP, 0)
        val zh = DiagnosticEventText.describe(entry, Locale.CHINA)
        assertTrue(zh.contains("[ROOT] ROOT_CLEANUP"))
        assertTrue(zh.contains("未确认"))
        assertFalse(zh.contains("已验证"))
        assertEquals("[ROOT] ROOT_CLEANUP (0)", DiagnosticEventText.describe(entry, Locale.US))
    }
}
