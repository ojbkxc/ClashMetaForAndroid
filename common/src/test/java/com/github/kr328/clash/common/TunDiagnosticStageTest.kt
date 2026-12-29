package com.github.kr328.clash.common

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.common.log.TunDiagnosticStage as TS
import com.github.kr328.clash.common.log.traceTunEstablish
import com.github.kr328.clash.common.log.traceTunOperation
import java.util.concurrent.CancellationException
import org.junit.Assert.*
import org.junit.Test

class TunDiagnosticStageTest {
    @Test fun descriptorsAndRejectionsHaveDistinctObservedStages() {
        val recorded = mutableListOf<TS>()
        val descriptor = Any()
        assertSame(descriptor, traceTunEstablish({ recorded.add(it) }) { descriptor })
        assertEquals(listOf(TS.ESTABLISH_STARTED, TS.DESCRIPTOR_RETURNED), recorded)
        recorded.clear()
        assertNull(traceTunEstablish<Any>({ recorded.add(it) }) { null })
        assertEquals(listOf(TS.ESTABLISH_STARTED, TS.ESTABLISH_REJECTED), recorded)
    }

    @Test fun establishExceptionsAreRethrownAndDoNotEmitSuccess() {
        for ((failure, stage) in listOf(
            SecurityException("sensitive input") to TS.ESTABLISH_SECURITY_EXCEPTION,
            IllegalStateException("sensitive input") to TS.ESTABLISH_EXCEPTION,
        )) {
            val recorded = mutableListOf<TS>()
            try {
                traceTunEstablish<Any>({ recorded.add(it) }) { throw failure }
                fail("establish exception swallowed")
            } catch (actual: Exception) {
                assertSame(failure, actual)
            }
            assertEquals(listOf(TS.ESTABLISH_STARTED, stage), recorded)
        }
    }

    @Test fun attachCleanupAndCancelNeverMisreportSuccess() {
        val recorded = mutableListOf<TS>()
        val failure = IllegalStateException("sensitive input")
        try {
            traceTunOperation(TS.ATTACH_STARTED, TS.ATTACH_RETURNED, TS.ATTACH_EXCEPTION,
                { recorded.add(it) }) { throw failure }
            fail("attach exception swallowed")
        } catch (actual: Exception) {
            assertSame(failure, actual)
        }
        assertEquals(listOf(TS.ATTACH_STARTED, TS.ATTACH_EXCEPTION), recorded)
        recorded.clear()
        traceTunOperation(TS.CLEANUP_STARTED, TS.CLEANUP_RETURNED, TS.CLEANUP_EXCEPTION,
            { recorded.add(it) }) {}
        assertEquals(listOf(TS.CLEANUP_STARTED, TS.CLEANUP_RETURNED), recorded)
        recorded.clear()
        try {
            traceTunOperation(TS.ATTACH_STARTED, TS.ATTACH_RETURNED, TS.ATTACH_EXCEPTION,
                { recorded.add(it) }) { throw CancellationException() }
        } catch (_: CancellationException) {}
        assertEquals(listOf(TS.ATTACH_STARTED), recorded)
    }

    @Test fun stageCodesAreStableBoundedAndNeverSerializeRawErrors() {
        assertEquals((1..22).toList(), TS.values().map { it.code })
        TS.values().forEach { stage ->
            val line = D.Entry(1, D.Source.TUN, stage.level, D.Event.TUN_STAGE, stage.code).line()
            assertEquals(stage.code, D.Entry.parse(line)?.detail)
            assertEquals("1|TUN|${stage.level.name}|TUN_STAGE|${stage.code}", line)
            assertNotEquals("VPN 阶段未知", TS.textFor(stage.code))
        }
        assertNull(D.Entry.parse("1|TUN|INFO|TUN_STAGE|999"))
        assertNull(D.Entry.parse("1|TUN|INFO|TUN_STAGE|-1"))
        assertEquals("VPN 阶段未知", TS.textFor(null))
    }

    @Test fun purposeStagesAreBoundedAndNeverIncludePrivateRuleDetails() {
        for (code in 1..11) {
            val line = D.Entry(1, D.Source.PROFILE, D.Level.INFO, D.Event.PURPOSE_ROUTE_STAGE, code).line()
            assertEquals("1|PROFILE|INFO|PURPOSE_ROUTE_STAGE|$code", line)
            assertEquals(code, D.Entry.parse(line)?.detail)
        }
        assertNull(D.Entry.parse("1|PROFILE|INFO|PURPOSE_ROUTE_STAGE|0"))
        assertNull(D.Entry.parse("1|PROFILE|INFO|PURPOSE_ROUTE_STAGE|12"))
    }
}
