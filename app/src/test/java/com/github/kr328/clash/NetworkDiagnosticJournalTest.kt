package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.log.DiagnosticEventText
import java.util.Locale
import org.junit.Assert.*
import org.junit.Test

class NetworkDiagnosticJournalTest {
    @Test fun fixedNetworkCodesRoundTripAndRejectOutOfRangeDetails() {
        for ((event, valid) in listOf(
            D.Event.NETWORK_PATH_TYPE to listOf(0, 1, 2, 3),
            D.Event.NETWORK_OBSERVE_REGISTRATION to listOf(0, 1),
            D.Event.NETWORK_PATH_OBSERVED to listOf(0, 1),
            D.Event.NETWORK_PATH_VALIDATION_STATE to listOf(0, 1, 2, 10, 11, 12, 20, 21, 22, 30, 31, 32),
            D.Event.NETWORK_PATH_BLOCKED_STATE to listOf(0, 1, 2, 10, 11, 12, 20, 21, 22, 30, 31, 32),
            D.Event.NETWORK_PATH_RESTORED to listOf(0, 4, 999),
            D.Event.NETWORK_VALIDATION_CHANGED to listOf(0, 1, 10, 11, 20, 21, 30, 31),
            D.Event.NETWORK_BLOCKED_CHANGED to listOf(0, 1, 10, 11, 20, 21, 30, 31),
        )) {
            for (detail in valid) {
                val entry = D.Entry(1, D.Source.NETWORK, D.Level.INFO, event, detail)
                assertEquals(entry, D.Entry.parse(entry.line()))
            }
        }
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_PATH_TYPE|4"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_OBSERVE_REGISTRATION|2"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_PATH_OBSERVED|2"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_PATH_VALIDATION_STATE|23"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_PATH_BLOCKED_STATE|40"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_VALIDATION_CHANGED|12"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_BLOCKED_CHANGED|99"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_PATH_RESTORED|1000"))
        assertNull(D.Entry.parse("1|NETWORK|INFO|NETWORK_PATH_LOST|1"))
        val lost = D.Entry(1, D.Source.NETWORK, D.Level.WARNING, D.Event.NETWORK_PATH_LOST)
        assertEquals(lost, D.Entry.parse(lost.line()))
    }

    @Test fun chineseTextDistinguishesConfirmedTransportAndStatusWithoutGuessingRadioGeneration() {
        fun describe(event: D.Event, detail: Int) =
            DiagnosticEventText.describe(D.Entry(1, D.Source.NETWORK, D.Level.INFO, event, detail), Locale.CHINA)
        assertTrue(describe(D.Event.NETWORK_PATH_TYPE, 1).contains("Wi-Fi"))
        val cell = describe(D.Event.NETWORK_PATH_TYPE, 2)
        assertTrue(cell.contains("移动网络"))
        assertFalse(cell.contains("5G"))
        assertFalse(cell.contains("4G"))
        assertTrue(describe(D.Event.NETWORK_BLOCKED_CHANGED, 11).contains("Wi-Fi · 受限"))
        assertTrue(describe(D.Event.NETWORK_VALIDATION_CHANGED, 20).contains("移动网络 · 未验证"))
        assertTrue(describe(D.Event.NETWORK_PATH_RESTORED, 999).contains("至少 999 秒"))
        assertTrue(describe(D.Event.NETWORK_PATH_VALIDATION_STATE, 20).contains("移动网络 · 状态未知"))
        assertTrue(describe(D.Event.NETWORK_PATH_VALIDATION_STATE, 22).contains("移动网络 · 已验证"))
        assertTrue(describe(D.Event.NETWORK_PATH_BLOCKED_STATE, 11).contains("Wi-Fi · 未受限"))
        assertTrue(describe(D.Event.NETWORK_PATH_OBSERVED, 0).contains("不代表已发生网络中断"))
    }
}
