package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.log.DiagnosticEventText
import org.junit.Assert.*
import org.junit.Test
import java.util.Locale

class AccountWebViewDiagnosticsTest {
    @Test fun compatibilityStatusIsBoundedAndPreservesFixedIdentity() {
        val descriptions = (0..8).map { code ->
            val row = D.Entry(1L, D.Source.ACCOUNT, D.Level.INFO, D.Event.ACCOUNT_WEBVIEW_STATUS, code)
            assertEquals(row, D.Entry.parse(row.line()))
            val description = DiagnosticEventText.describe(row, Locale.SIMPLIFIED_CHINESE)
            assertTrue(description.contains("ACCOUNT_WEBVIEW_STATUS"))
            assertTrue(description.endsWith("($code)"))
            description
        }
        assertEquals(9, descriptions.toSet().size)
        assertNull(D.Entry.parse("1|ACCOUNT|INFO|ACCOUNT_WEBVIEW_STATUS|9"))
        assertNull(D.Entry.parse("1|ACCOUNT|INFO|ACCOUNT_WEBVIEW_STATUS|-1"))
        assertNull(D.Entry.parse("1|ACCOUNT|INFO|ACCOUNT_WEBVIEW_STATUS|not-a-number"))
    }
}
