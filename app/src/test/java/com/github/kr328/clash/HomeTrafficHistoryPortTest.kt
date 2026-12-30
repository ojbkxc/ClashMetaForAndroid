package com.github.kr328.clash

import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.service.traffic.TrafficHistoryClearResult
import com.github.kr328.clash.service.traffic.TrafficHistoryRead
import com.github.kr328.clash.service.traffic.TrafficHistoryScope
import java.util.UUID
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class HomeTrafficHistoryPortTest {
    private val scope = TrafficHistoryScope(ConnectionEngine.RUST, UUID(1, 1))
    private val other = TrafficHistoryScope(ConnectionEngine.GO, UUID(2, 1))
    private fun ranking(s: TrafficHistoryScope, renewed: Boolean = true) =
        ActiveTrafficRanking(s.profileId.toString(), 1L, true, emptyList(), emptyList(), emptyList(),
            historyViewRenewed = renewed)

    private inner class Manager : HistoryBoundManager {
        var current = true
        var openResult = true
        var opens = mutableListOf<UUID>()
        var closes = mutableListOf<UUID>()
        var samples = mutableListOf<Pair<TrafficHistoryScope, UUID?>>()
        var reads = 0
        var clears = 0
        var onOpen: (suspend () -> Unit)? = null
        var onSample: (suspend () -> Unit)? = null
        var answer: ((TrafficHistoryScope) -> ActiveTrafficRanking?)? = { ranking(it) }
        var afterRead: (() -> Unit)? = null
        var afterClear: (() -> Unit)? = null
        override fun isCurrent() = current
        override suspend fun readAll(expected: TrafficHistoryScope): TrafficHistoryRead {
            reads++
            afterRead?.invoke()
            return TrafficHistoryRead.Missing
        }
        override suspend fun clear(expected: TrafficHistoryScope, epoch: UUID, revision: Long): TrafficHistoryClearResult {
            clears++
            afterClear?.invoke()
            return TrafficHistoryClearResult.Stale
        }
        override suspend fun open(expected: TrafficHistoryScope, viewId: UUID): Boolean {
            opens += viewId
            onOpen?.invoke()
            return openResult
        }
        override suspend fun close(viewId: UUID) { closes += viewId }
        override suspend fun sample(expected: TrafficHistoryScope, viewId: UUID?): ActiveTrafficRanking? {
            samples += expected to viewId
            onSample?.invoke()
            return answer?.invoke(expected)
        }
    }

    private inner class Harness {
        var manager = Manager()
        var resolved = 0
        var elapsed = 0L
        val port = ScopedHomeTrafficHistoryPort(
            resolve = { resolved++; manager },
            elapsedMillis = { elapsed },
            closeOwner = { handle, nonce -> (handle as Manager).closes += nonce },
        )
    }

    @Test fun sameForegroundUsesOneNonceAndOneCoreSamplePerExistingPoll() = runBlocking {
        val h = Harness(); val m = h.manager
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(1, h.resolved)
        assertEquals(1, m.opens.size)
        assertEquals(listOf(scope to m.opens.single(), scope to m.opens.single()), m.samples)
        h.port.retireRanking()
        h.port.retireRanking()
        assertEquals(m.opens, m.closes)
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertNotEquals(m.opens[0], m.opens[1])
        assertEquals(2, h.resolved)
    }

    @Test fun foregroundPollGapOrSustainedUnavailableResultReopensBeforeViewExpiry() = runBlocking {
        val h = Harness(); val m = h.manager
        assertNotNull(h.port.sampleActiveRanking(scope))
        h.elapsed = 3_000
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(1, m.opens.size)
        m.answer = { null }
        h.elapsed = 30_000
        assertNull(h.port.sampleActiveRanking(scope))
        assertEquals(1, m.opens.size)
        h.elapsed = 43_001 // no confirmed result for 40s
        assertNull(h.port.sampleActiveRanking(scope))
        assertEquals(2, m.opens.size)
        assertEquals(listOf(m.opens.first()), m.closes)
        assertEquals(4, m.samples.size)
        assertTrue(m.samples.all { it.second != null })
        m.answer = { ranking(it) }
        h.elapsed = 1L // defensive monotonic epoch regression
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(3, m.opens.size)
        assertEquals(m.opens.take(2), m.closes)
    }

    @Test fun deniedViewFallsBackOnceOnSameManagerNeverTwoCoreReads() = runBlocking {
        val h = Harness(); val m = h.manager
        m.openResult = false
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(1, h.resolved)
        assertEquals(1, m.opens.size)
        assertEquals(listOf(scope to null), m.samples)
        assertEquals(m.opens, m.closes)
    }

    @Test fun attemptedHistoryReturningUnknownNeverFallBackToAnotherSourceRead() = runBlocking {
        val h = Harness(); val m = h.manager
        m.answer = { null }
        assertNull(h.port.sampleActiveRanking(scope))
        assertEquals(1, m.samples.size)
        assertNotNull(m.samples.single().second)
        assertNull(h.port.sampleActiveRanking(scope))
        assertEquals(1, m.opens.size)
        assertEquals(2, m.samples.size)
        h.port.retireRanking()
        assertEquals(m.opens, m.closes)
    }

    @Test fun retireWhileOpenInFlightClosesExactNonceAfterOpenDrainsWithoutSampling() = runBlocking {
        val h = Harness(); val m = h.manager
        val release = CompletableDeferred<Unit>()
        m.onOpen = { release.await() }
        val work = async(start = CoroutineStart.UNDISPATCHED) { h.port.sampleActiveRanking(scope) }
        assertEquals(1, m.opens.size)
        h.port.retireRanking()
        assertTrue(m.closes.isEmpty()) // must not close before an in-flight open completes
        release.complete(Unit)
        assertNull(work.await())
        assertEquals(m.opens, m.closes)
        assertTrue(m.samples.isEmpty())
    }

    @Test fun cancelDuringOpenClosesUncertainNonceOnceEvenWithoutReply() = runBlocking {
        val h = Harness(); val m = h.manager
        val release = CompletableDeferred<Unit>()
        m.onOpen = { release.await() }
        val work = async(start = CoroutineStart.UNDISPATCHED) { h.port.sampleActiveRanking(scope) }
        assertEquals(1, m.opens.size)
        work.cancelAndJoin()
        h.port.retireRanking()
        assertEquals(m.opens, m.closes)
        assertTrue(m.samples.isEmpty())
    }

    @Test fun retiredSampleAndForeignProfileReplyCannotEscapeOldView() = runBlocking {
        val h = Harness(); val m = h.manager
        val release = CompletableDeferred<Unit>()
        m.onSample = { release.await() }
        val work = async(start = CoroutineStart.UNDISPATCHED) { h.port.sampleActiveRanking(scope) }
        assertEquals(1, m.samples.size)
        h.port.retireRanking()
        release.complete(Unit)
        assertNull(work.await())
        assertEquals(m.opens, m.closes)
        m.onSample = null
        m.answer = { ranking(other) }
        assertNull(h.port.sampleActiveRanking(scope))
        assertEquals(2, m.opens.size)
        assertEquals(m.opens, m.closes)
    }

    @Test fun managerAndProfileReplacementRetireOriginalNonceWithoutRebindingClose() = runBlocking {
        val h = Harness(); val first = h.manager
        assertNotNull(h.port.sampleActiveRanking(scope))
        first.current = false
        h.manager = Manager()
        val second = h.manager
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(first.opens, first.closes)
        assertNotEquals(first.opens.single(), second.opens.single())
        assertNotNull(h.port.sampleActiveRanking(other))
        assertEquals(2, second.opens.size)
        assertEquals(listOf(second.opens.first()), second.closes)
        assertEquals(listOf(scope, other), second.samples.map { it.first })
        h.port.retireRanking()
        assertEquals(second.opens, second.closes)
    }

    @Test fun readAndConfirmedClearResolveExactlyOneCurrentManagerAndNeverReplay() = runBlocking {
        val h = Harness(); val m = h.manager
        m.afterRead = { m.current = false }
        assertEquals(TrafficHistoryRead.Unavailable, h.port.readAll(scope))
        assertEquals(1, m.reads)
        assertEquals(1, h.resolved)
        m.current = true
        m.afterClear = { m.current = false }
        assertEquals(TrafficHistoryClearResult.Unavailable, h.port.clear(scope, UUID(3, 4), 1))
        assertEquals(1, m.clears)
        assertEquals(2, h.resolved)
        m.current = true; m.afterRead = null
        assertEquals(TrafficHistoryRead.Missing, h.port.readAll(scope))
        assertEquals(1, m.clears)
        assertEquals(2, m.reads)
        assertTrue(m.samples.isEmpty())
    }
    @Test fun liveOrdinaryFallbackDoesNotRenewExpiredHistoryViewAndDoesNotFlicker() = runBlocking {
        val h = Harness(); val m = h.manager
        assertNotNull(h.port.sampleActiveRanking(scope))
        h.elapsed = 30_000
        m.answer = { ranking(it, renewed = false) }
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(1, m.opens.size)
        h.elapsed = 40_001
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(2, m.opens.size)
        assertEquals(listOf(m.opens.first()), m.closes)
        assertEquals(3, m.samples.size) // no fallback duplication
        m.answer = { ranking(it, renewed = true) }
        h.elapsed = 70_000
        assertNotNull(h.port.sampleActiveRanking(scope))
        h.elapsed = 99_000
        assertNotNull(h.port.sampleActiveRanking(scope))
        assertEquals(2, m.opens.size) // valid heartbeat retains baseline beyond 40s absolute age
    }

}
