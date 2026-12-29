package com.github.kr328.clash.core.model

import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class ActiveConnectionDetailsTest {
    private fun id(n: Int) = UUID(0, n.toLong())
    private val scope = ConnectionScope(ConnectionEngine.GO, id(1), id(2), 7L)
    private val caps = ConnectionDetailCapabilities(true, true, true, true, true, true)
    private fun token(n: Int = 12, nanos: Long = 1_000_000_000L, scope: ConnectionScope = this.scope) =
        ConnectionSampleToken(scope, id(n), nanos)
    private fun row(n: Int, up: Long = 50, down: Long = 70) = ConnectionObservation(
        id(n), "com.fixture.app", 10001,
        ConnectionDestination(ConnectionDestinationKind.DOMAIN, "h.fixture.test"),
        ConnectionRuleHit("DomainSuffix", "fixture.test"),
        ConnectionActualChain(listOf("line 1", "policy"), ConnectionChainOrder.LEAF_FIRST),
        ConnectionCounters(up, down),
    )
    private fun result(
        entries: List<ConnectionObservation>, token: ConnectionSampleToken = token(),
        capabilities: ConnectionDetailCapabilities = caps, live: ConnectionScope? = token.scope,
        complete: Boolean = true, before: ActiveConnectionSnapshot? = null,
        verifier: (String, Int?) -> Boolean = { a, u -> a == "com.fixture.app" && u == 10001 },
    ) = ActiveConnectionSnapshot.create(token, live, capabilities, complete, entries, before, verifier)

    private fun snapshot(result: ConnectionSnapshotResult) =
        (result as ConnectionSnapshotResult.Available).snapshot
    private fun page(snapshot: ActiveConnectionSnapshot, cursor: ConnectionPageCursor? = null,
                     count: Int = ActiveConnectionSnapshot.MAX_PAGE_ROWS) =
        snapshot.page(snapshot.token.scope, cursor, count) as ActiveConnectionsPage.Available
    private fun all(snap: ActiveConnectionSnapshot): List<ActiveConnectionRow> {
        val result = mutableListOf<ActiveConnectionRow>()
        var cursor: ConnectionPageCursor? = null
        do {
            val p = page(snap, cursor)
            assertEquals(snap.token, p.token)
            assertTrue(p.rows.size <= ActiveConnectionSnapshot.MAX_PAGE_ROWS)
            assertTrue(p.rows.sumOf(ActiveConnectionSnapshot::estimatedBytes) + 256 <=
                ActiveConnectionSnapshot.MAX_PAGE_ESTIMATED_BYTES)
            if (p.next != null) assertTrue(p.rows.isNotEmpty())
            result.addAll(p.rows)
            cursor = p.next
        } while (cursor != null)
        return result
    }

    @Test fun oldRankingCannotInventConnectionDetail() {
        var calls = 0
        assertSame(ConnectionSnapshotResult.Unsupported,
            result(listOf(row(3)), capabilities = ConnectionDetailCapabilities.UNSUPPORTED) { _, _ -> calls++; true })
        assertEquals(0, calls)
    }

    @Test fun realFieldsAndIndependentCapabilitiesForBothEngines() {
        for (engine in ConnectionEngine.values()) {
            val current = scope.copy(engine = engine)
            val full = snapshot(result(listOf(row(3)), token(scope = current)))
            val r = page(full).rows.single()
            assertEquals("com.fixture.app", r.application.value)
            assertEquals("h.fixture.test", r.destination.value?.value)
            assertEquals("DomainSuffix", r.matchedRule.value?.type)
            assertEquals("fixture.test", r.matchedRule.value?.payload)
            assertEquals(listOf("line 1", "policy"), r.chain.value?.hops)
            assertEquals(ConnectionChainOrder.LEAF_FIRST, r.chain.value?.order)
            assertEquals(120L, r.counters.value?.total)
            assertEquals(ConnectionRateState.UNKNOWN, r.rate.state)
            val partialCapabilities = caps.copy(application = false, matchedRule = false, actualChain = false, counters = false)
            val p = page(snapshot(result(listOf(row(3)), token(scope = current), partialCapabilities))).rows.single()
            assertEquals(ConnectionFieldState.UNSUPPORTED, p.application.state)
            assertEquals(ConnectionFieldState.UNSUPPORTED, p.matchedRule.state)
            assertEquals(ConnectionFieldState.UNSUPPORTED, p.chain.state)
            assertEquals(ConnectionFieldState.UNSUPPORTED, p.counters.state)
            assertEquals(ConnectionRateState.UNSUPPORTED, p.rate.state)
            assertNull(p.matchedRule.value)
            assertNull(p.chain.value)
        }
    }

    @Test fun absentDataIsUnknownNeverZeroOrGuessedMatch() {
        val r = page(snapshot(result(listOf(ConnectionObservation(id(3)))))).rows.single()
        listOf(r.application, r.destination, r.matchedRule, r.chain, r.counters).forEach {
            assertSame(ConnectionFieldState.UNKNOWN, it.state)
            assertNull(it.value)
        }
        assertEquals(ConnectionRateState.UNKNOWN, r.rate.state)
        assertNull(r.rate.uploadPerSecond)
        val empty = page(snapshot(result(emptyList())))
        assertTrue(empty.complete)
        assertTrue(empty.rows.isEmpty())
        assertEquals(0, empty.observedCount)
        assertNull(empty.next)
    }

    @Test fun duplicateIdentityAndOversizedSamplesRejectAsWhole() {
        assertSame(ConnectionSnapshotResult.InvalidObservation, result(listOf(row(3), row(3))))
        assertSame(ConnectionSnapshotResult.LimitExceeded, result(List(4097) { row(it + 10) }))
        val huge = List(1024) { i ->
            ConnectionObservation(id(i + 10),
                chain = ConnectionActualChain(List(8) { "a".repeat(128) }, ConnectionChainOrder.ROOT_FIRST))
        }
        assertSame(ConnectionSnapshotResult.LimitExceeded, result(huge))
    }

    @Test fun scopedTokenMustMatchAllEngineProfileOwnerAndGeneration() {
        var calls = 0
        for (other in listOf(null, scope.copy(engine = ConnectionEngine.RUST), scope.copy(profileId = id(20)),
            scope.copy(ownerEpoch = id(22)), scope.copy(generation = 8L))) {
            assertSame(ConnectionSnapshotResult.Stale, result(listOf(row(3)), live = other) { _, _ -> calls++; true })
        }
        assertEquals(0, calls)
        val snap = snapshot(result(listOf(row(3), row(4))))
        val cursor = page(snap, count = 1).next!!
        assertSame(ActiveConnectionsPage.Stale, snap.page(scope.copy(generation = 8), cursor))
        val nextSample = snapshot(result(listOf(row(3), row(4)), token(13)))
        assertSame(ActiveConnectionsPage.Stale, nextSample.page(scope, cursor))
        assertSame(ActiveConnectionsPage.InvalidCursor, snap.page(scope, ConnectionPageCursor(snap.token, -1)))
        assertSame(ActiveConnectionsPage.InvalidCursor, snap.page(scope, ConnectionPageCursor(snap.token, 3)))
        assertSame(ActiveConnectionsPage.InvalidCursor, snap.page(scope, pageSize = 33))
    }

    @Test fun orderingAndPagingAreStableFor20_500_4096() {
        for (n in listOf(20, 500, 4096)) {
            val rows = List(n) { row(it + 20) }
            val sample = snapshot(result(rows.reversed()))
            val sorted = all(sample)
            assertEquals(rows.map { it.id }, sorted.map { it.id })
            val nextResult = snapshot(result(rows.mapIndexed { i, _ -> row(i + 20, up = i * 99L) },
                token(13, 3_000_000_000L), before = sample))
            assertEquals(sorted.map { it.id }, all(nextResult).map { it.id })
            assertTrue(page(sample).complete)
            assertEquals(n, page(sample).observedCount)
        }
    }

    @Test fun longRowsHavePageByteBudgetAndNoMissingOrDuplicateRows() {
        val rows = List(60) { i ->
            ConnectionObservation(id(i + 10), chain = ConnectionActualChain(
                List(8) { "x".repeat(128) }, ConnectionChainOrder.ROOT_FIRST))
        }
        val snap = snapshot(result(rows))
        assertTrue(page(snap).rows.size < ActiveConnectionSnapshot.MAX_PAGE_ROWS)
        assertEquals(rows.map { it.id }, all(snap).map { it.id })
    }

    @Test fun ratesUseActualElapsedTimeAndOnlySameScopeSameId() {
        val before = snapshot(result(listOf(row(3, 100, 100), row(4, 200, 200))))
        val next = snapshot(result(listOf(row(3, 220, 130), row(4, 199, 230), row(5, 900, 900)),
            token(13, 2_500_000_000L), before = before))
        val values = all(next).associateBy { it.id }
        val r = values.getValue(id(3)).rate
        // 120 bytes over 1.5 seconds, not configured polling interval.
        assertEquals(ConnectionRateState.OBSERVED, r.state)
        assertEquals(80L, r.uploadPerSecond)
        assertEquals(20L, r.downloadPerSecond)
        assertEquals(ConnectionRateState.COUNTER_RESET, values.getValue(id(4)).rate.state)
        assertNull(values.getValue(id(4)).rate.uploadPerSecond)
        assertEquals(ConnectionRateState.UNKNOWN, values.getValue(id(5)).rate.state)
        for (other in listOf(scope.copy(engine = ConnectionEngine.RUST), scope.copy(profileId = id(20)),
            scope.copy(ownerEpoch = id(22)), scope.copy(generation = 8L))) {
            val s = snapshot(result(listOf(row(3, 220, 130)), token(13, 2_500_000_000L, other),before = before))
            assertEquals(ConnectionRateState.UNKNOWN, page(s).rows.single().rate.state)
        }
        for (t in listOf(token(12, 2_500_000_000L), token(13, 1_000_000_000L), token(13, 1L))) {
            val s = snapshot(result(listOf(row(3, 220, 130)), t, before = before))
            assertEquals(ConnectionRateState.UNKNOWN, page(s).rows.single().rate.state)
        }
    }

    @Test fun rateOverflowSaturatesAndZeroCountersStayReal() {
        val before = snapshot(result(listOf(row(3, 0, 0)), token(12, 0L)))
        val next = snapshot(result(listOf(row(3, Long.MAX_VALUE, Long.MAX_VALUE)), token(13, 1L), before = before))
        val r = page(next).rows.single()
        assertEquals(Long.MAX_VALUE, r.counters.value?.total)
        assertEquals(Long.MAX_VALUE, r.rate.uploadPerSecond)
        assertEquals(Long.MAX_VALUE, r.rate.downloadPerSecond)
        val zero = snapshot(result(listOf(row(3, 0, 0)), token(13, 1L), before = before))
        assertEquals(0L, page(zero).rows.single().rate.uploadPerSecond)
    }

    @Test fun identityMemoizedBoundedAndUnknownWithoutVerifier() {
        val rows = List(500) { i -> ConnectionObservation(id(i + 10), "com.fixture.app$i", 10000+i) }
        var calls = 0
        val snap = snapshot(result(rows) { _, _ -> calls++; false })
        assertEquals(128, calls)
        assertFalse(page(snap).complete)
        assertTrue(all(snap).all { it.application.state == ConnectionFieldState.UNKNOWN })
        calls = 0
        val same = snapshot(result(List(500) { row(it + 10) }, complete = false) { _, _ -> calls++; true })
        assertEquals(1, calls)
        assertFalse(page(same).complete)
    }

    @Test fun noUrlCredentialRegexOrPartialChainLeaksInLocalSummary() {
        val malicious = ConnectionObservation(id(3), "https://user:secret@fixture.test", 999,
            ConnectionDestination(ConnectionDestinationKind.DOMAIN, "https://user:secret@fixture.test"),
            ConnectionRuleHit("PROCESSPATH", "/secret/credential"),
            ConnectionActualChain(listOf("ok", "vless://a@secret.test"), ConnectionChainOrder.LEAF_FIRST),
            ConnectionCounters(0,0))
        val r = page(snapshot(result(listOf(malicious)))).rows.single()
        assertNull(r.application.value)
        assertNull(r.destination.value)
        assertEquals("PROCESSPATH", r.matchedRule.value?.type)
        assertNull(r.matchedRule.value?.payload)
        assertNull(r.chain.value)
        for (objectToLog in listOf(malicious, r, r.matchedRule, r.chain, malicious.chain, malicious.destination)) {
            assertFalse(objectToLog.toString().contains("secret"))
            assertFalse(objectToLog.toString().contains("credential"))
        }
        val tooMany = ConnectionObservation(id(4),
            chain = ConnectionActualChain(List(10_000) { "line" }, ConnectionChainOrder.ROOT_FIRST),
            matchedRule = ConnectionRuleHit("secret", "fixture.test"))
        val rejected = page(snapshot(result(listOf(tooMany)))).rows.single()
        assertEquals(ConnectionFieldState.UNKNOWN, rejected.chain.state)
        assertEquals(ConnectionFieldState.UNKNOWN, rejected.matchedRule.state)
    }

    @Test fun destinationsAreLiteralOrValidatedDomainsAndNoGuessing() {
        val inputs = listOf(
            ConnectionDestination(ConnectionDestinationKind.DOMAIN, "Fixture.Test.") to "fixture.test",
            ConnectionDestination(ConnectionDestinationKind.IPV4, "192.0.2.1") to "192.0.2.1",
            ConnectionDestination(ConnectionDestinationKind.IPV6, "2001:DB8::1") to "2001:db8::1",
            ConnectionDestination(ConnectionDestinationKind.IPV6, "::ffff:192.0.2.1") to "::ffff:192.0.2.1",
            ConnectionDestination(ConnectionDestinationKind.IPV6, "::") to "::",
            ConnectionDestination(ConnectionDestinationKind.IPV6, "abc:::1") to null,
            ConnectionDestination(ConnectionDestinationKind.IPV6, "1:2:3:4:5:6:7:8::") to null,
            ConnectionDestination(ConnectionDestinationKind.IPV6, "fe80::1%wlan0") to null,
            ConnectionDestination(ConnectionDestinationKind.IPV4, "192.0.2.999") to null,
            ConnectionDestination(ConnectionDestinationKind.DOMAIN, "foo.test\u202e") to null,
            ConnectionDestination(ConnectionDestinationKind.DOMAIN, "foo.test/path") to null,
        )
        for ((input, expected) in inputs) {
            val actual = page(snapshot(result(listOf(ConnectionObservation(id(3), destination = input))))).rows.single()
            assertEquals(expected, actual.destination.value?.value)
        }
    }

    @Test fun chainMustBeActualOrderedAndImmutable() {
        val source = mutableListOf("one", "two")
        val chain = ConnectionActualChain(source, ConnectionChainOrder.ROOT_FIRST)
        source[0] = "wrong"
        val row = page(snapshot(result(listOf(ConnectionObservation(id(3), chain = chain))))).rows.single()
        assertEquals(listOf("one", "two"), row.chain.value?.hops)
        assertTrue(runCatching { (row.chain.value!!.hops as MutableList)[0] = "mutated" }.isFailure)
        val unknown = page(snapshot(result(listOf(ConnectionObservation(id(3),
            chain = ConnectionActualChain(listOf("one"), ConnectionChainOrder.UNKNOWN)))))).rows.single()
        assertEquals(ConnectionFieldState.UNKNOWN, unknown.chain.state)
    }
}
