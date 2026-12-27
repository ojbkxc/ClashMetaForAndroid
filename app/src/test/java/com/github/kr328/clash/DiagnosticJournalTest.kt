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
        val update = D.Entry.parse("123|UPDATE|INFO|UPDATE_TARGET_BUILD|200032|v2.0.4")
        assertEquals(200032, update?.detail)
        assertEquals("v2.0.4", update?.releaseTag)
        assertEquals(update, D.Entry.parse(update!!.line()))
        assertNull(D.Entry.parse("123|UPDATE|INFO|UPDATE_TARGET_BUILD|200032|https://private.invalid/secret"))
        assertNull(D.Entry.parse("123|APP|INFO|PROCESS_STARTED|200032"))
    }

    @Test fun clearRemovesBothProcessesAndExceptionDetailsAndKeepsNewLogs() {
        val temp = java.nio.file.Files.createTempDirectory("diagnostic-clear").toFile()
        try {
            D.init(temp, background = true, versionCode = 200031)
            D.recordCrash(IllegalStateException())
            D.recordServiceException(D.Source.TUN, IllegalStateException())
            D.recordServiceException(D.Source.PROFILE, IllegalArgumentException())
            assertTrue(D.exceptionDetails().any { it.source == D.Source.TUN })
            assertTrue(D.exceptionDetails().any { it.source == D.Source.PROFILE })
            D.init(temp, background = false, versionCode = 200031)
            D.recordUpdateException(IllegalArgumentException(), D.Event.UPDATE_DIALOG_FAILED)
            D.recordCrash(RuntimeException())
            val dir = temp.resolve("app-diagnostics")
            dir.resolve("app.old").writeText("1|APP|INFO|PROCESS_STARTED|\n")
            dir.resolve("service.current").writeText("1|TUN|INFO|SERVICE_READY|\n")
            dir.resolve("unrelated").writeText("keep")
            assertTrue(D.exceptionDetails().size >= 2)
            assertTrue(D.clearRetained())
            assertTrue(D.exceptionDetails().isEmpty())
            assertTrue(D.snapshot().isEmpty())
            assertFalse(dir.resolve("app.old").exists())
            assertFalse(dir.resolve("service.current").exists())
            assertEquals("keep", dir.resolve("unrelated").readText())
            // The persistent cutoff also rejects stale data left by an interrupted write.
            dir.resolve("app.current").writeText("1|APP|INFO|PROCESS_STARTED|\n")
            assertTrue(D.snapshot().isEmpty())
            val cutoff = dir.resolve("cleared-at").readText().toLong()
            while (System.currentTimeMillis() <= cutoff) Thread.sleep(1)
            D.recordCrash(IllegalArgumentException())
            assertTrue(D.exceptionDetails().any { it.versionCode == 200031 })
            assertTrue(D.snapshot().any { it.event == D.Event.CRASH_DETECTED })
        } finally {
            D.clearRetained()
            temp.deleteRecursively()
        }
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
