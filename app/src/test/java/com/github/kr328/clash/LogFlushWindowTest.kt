package com.github.kr328.clash

import com.github.kr328.clash.log.LogFlushWindow
import org.junit.Assert.*
import org.junit.Test

class LogFlushWindowTest {
    @Test fun quietTailFlushesAtDeadlineWithoutAnotherMessage() {
        val window = LogFlushWindow()
        assertFalse(window.pending)
        window.appended(10)
        assertEquals(500L, window.remaining(10))
        assertFalse(window.due(509))
        assertTrue(window.due(510))
        assertEquals(0L, window.remaining(511))
    }

    @Test fun continuousBurstNeverExtendsFirstLineDeadline() {
        val window = LogFlushWindow()
        window.appended(100)
        repeat(20) { window.appended(300L + it) }
        assertFalse(window.due(599))
        assertTrue(window.due(600))
    }

    @Test fun fastBurstFlushesByLineCountAndStartsNewWindow() {
        val window = LogFlushWindow()
        repeat(31) { window.appended(100) }
        assertFalse(window.due(100))
        window.appended(100)
        assertTrue(window.due(100))
        window.flushed()
        assertFalse(window.pending)
        assertFalse(window.due(1000))
        window.appended(1000)
        assertEquals(500L, window.remaining(1000))
    }
}
