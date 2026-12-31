package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import org.junit.Assert.*
import org.junit.Test
import java.io.IOException
import java.util.GregorianCalendar
import java.util.TimeZone
import java.util.UUID

class TrafficHistoryStoreTest {
    private val zone = "Asia/Shanghai"
    private val dims = TrafficHistoryDimension.values()
    private val profile = UUID(0, 1)
    private val scope = ConnectionScope(ConnectionEngine.RUST, profile, UUID(0, 2), 1)
    private val key = TrafficHistoryScope(scope.engine, scope.profileId)
    private class Blobs : TrafficHistoryBlobs {
        val data = HashMap<TrafficHistoryScope, ByteArray>()
        var writes = 0
        var failBefore = false
        var failAfter = false
        override fun read(scope: TrafficHistoryScope) = data[scope]?.copyOf()
        override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) {
            if (failBefore) throw IOException("fixture")
            data[scope] = bytes.copyOf(); writes++
            if (failAfter) throw IOException("fixture")
        }
    }
    private fun time(year: Int, month: Int, day: Int, hour: Int = 12, minute: Int = 0): Long =
        GregorianCalendar(TimeZone.getTimeZone(zone)).apply {
            clear(); set(year, month - 1, day, hour, minute, 0)
        }.timeInMillis
    private val now = time(2024, 3, 1)
    private fun rows(up: Long, down: Long = 0, index: Int = 0) =
        listOf(
            TrafficHistoryDelta(dims[0], "com.example.app$index", up, down),
            TrafficHistoryDelta(dims[1], "example$index.invalid", up, down),
            TrafficHistoryDelta(dims[2], "Fixture $index", up, down),
        )
    private fun batch(l: TrafficHistoryLease, seq: Long, at: Long = now, entries: List<TrafficHistoryDelta> = rows(7), elapsed: Long = seq) =
        TrafficHistoryBatch(l.scope, l.dataEpoch, seq, at, elapsed, l.zoneId, entries)
    private fun ledger(store: TrafficHistoryStore, at: Long = now, s: TrafficHistoryScope = key) =
        (store.readAll(s, at) as TrafficHistoryRead.Available).ledger
    private fun read(store: TrafficHistoryStore, period: TrafficHistoryPeriod = TrafficHistoryPeriod.TODAY, at: Long = now,
                     s: TrafficHistoryScope = key) = ledger(store, at, s).periods.getValue(period)
    private fun assertTotals(snapshot: TrafficHistoryPeriodView, up: Long, down: Long = 0) {
        assertEquals(up, snapshot.upload); assertEquals(down, snapshot.download)
        for (dim in dims) {
            assertEquals(up, snapshot.rows.getValue(dim).sumOf { it.upload })
            assertEquals(down, snapshot.rows.getValue(dim).sumOf { it.download })
        }
    }
    private fun fixture(blobs: Blobs = Blobs()) = TrafficHistoryStore(blobs, minWriteIntervalMillis = 0)
    @Test fun markerPersistsAcrossDisconnectAndOwnerRestartWithoutDuplicatingTotals() {
        val storage = Blobs()
        val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
        assertSame(TrafficHistoryRead.Missing, store.readAll(key, now))
        val l = store.activate(scope, zone, now)!!
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1, entries = emptyList()), now))
        assertFalse(ledger(store).everRecorded)
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 2, entries = rows(10, 5)), now))
        store.retire(l)
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 3), now))
        val recovered = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
        assertTrue(ledger(recovered).everRecorded)
        assertTotals(read(recovered), 10, 5)
        val newScope = scope.copy(ownerEpoch = UUID(0, 3))
        val next = recovered.activate(newScope, zone, now)!!
        assertEquals(1L, next.nextSequence)
        assertEquals(TrafficHistoryCommit.APPLIED, recovered.append(next, batch(next, 1, entries = emptyList()), now))
        assertEquals(TrafficHistoryCommit.APPLIED, recovered.append(next, batch(next, 2, entries = rows(4, 3)), now))
        assertTotals(read(recovered), 14, 8)
    }
    @Test fun exactRetryRequiresSameCanonicalDigestAndRejectsGap() {
        val store = fixture()
        val l = store.activate(scope, zone, now)!!
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2), now))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1), now))
        assertEquals(TrafficHistoryCommit.ALREADY_APPLIED, store.append(l, batch(l, 1, entries = rows(7).reversed()), now + 60_000))
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 1, entries = rows(8)), now))
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2, elapsed = 1), now))
        assertTotals(read(store), 7)
    }
    @Test fun uncertainAtomicCommitSettlesByDurableExactReadback() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        val b = batch(l, 1)
        storage.failAfter = true
        assertEquals(TrafficHistoryCommit.UNAVAILABLE, store.append(l, b, now))
        assertFalse(store.canCapture(l, now + 60_000, 60_000_000_000L))
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2), now))
        storage.failAfter = false
        assertEquals(TrafficHistoryCommit.ALREADY_APPLIED, store.append(l, b, now))
        assertEquals(1, storage.writes)
        assertTotals(read(store), 7)
    }
    @Test fun failedBeforeWriteOrInvalidProvisionalCannotCreatePhantomTotals() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        storage.failBefore = true
        assertEquals(TrafficHistoryCommit.UNAVAILABLE, store.append(l, batch(l, 1), now))
        assertSame(TrafficHistoryRead.Missing, store.readAll(key, now))
        storage.failBefore = false
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 1, entries = rows(Long.MAX_VALUE, 1)), now))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1), now))
        assertTotals(read(store), 7)
    }
    @Test fun clearIsExactEpochScopedAndKeepsVisibilityMarker() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        store.append(l, batch(l, 1), now)
        assertSame(TrafficHistoryClearResult.Stale, store.clear(key, UUID(0, 7), 1, now))
        assertSame(TrafficHistoryClearResult.Stale, store.clear(key, l.dataEpoch, 0, now))
        val cleared = store.clear(key, l.dataEpoch, 1, now) as TrafficHistoryClearResult.Cleared
        assertEquals(2L, cleared.ledger.revision)
        assertTrue(cleared.ledger.everRecorded)
        cleared.ledger.periods.values.forEach { assertTotals(it, 0) }
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2), now))
        assertSame(TrafficHistoryClearResult.Stale, store.clear(key, l.dataEpoch, 1, now))
        val snapshot = ledger(TrafficHistoryStore(storage, minWriteIntervalMillis = 0))
        assertTrue(snapshot.everRecorded); assertNotEquals(l.dataEpoch, snapshot.dataEpoch)
        snapshot.periods.values.forEach { assertTotals(it, 0) }
        val fresh = store.activate(scope, zone, now)!!
        assertEquals(1L, fresh.nextSequence)
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(fresh, batch(fresh, 1), now))
        assertTotals(read(store), 7)
    }
    @Test fun switchingProfileAndEngineIsolatedAndFencesLateBatch() {
        val store = fixture(); val l = store.activate(scope, zone, now)!!
        store.append(l, batch(l, 1), now)
        val go = scope.copy(engine = ConnectionEngine.GO)
        val goKey = TrafficHistoryScope(go.engine, go.profileId)
        val other = store.activate(go, zone, now)!!
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2), now))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(other, batch(other, 1, entries = rows(99).map {
            if (it.dimension == dims[1]) TrafficHistoryDelta(dims[1], "service:openai", it.upload, it.download) else it
        }), now))
        assertTotals(read(store), 7)
        assertTotals(read(store, s = goKey), 99)
        assertTrue(store.clear(goKey, other.dataEpoch, 1, now) is TrafficHistoryClearResult.Cleared)
        assertTotals(read(store), 7)
        assertSame(TrafficHistoryRead.Missing, store.readAll(key.copy(profileId = UUID(0, 3)), now))
    }
    @Test fun localLeapMonthRolloverReadDoesNotPruneAndTrustedWriteDoes() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
        val feb = time(2024, 2, 29); val dec = time(2023, 12, 31); val jan = time(2024, 1, 1)
        val l = store.activate(scope, zone, dec)!!
        for ((seq, at) in listOf(dec, jan, feb, now).withIndex()) {
            assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, seq + 1L, at), at))
        }
        assertTotals(read(store), 7)
        assertTotals(read(store, TrafficHistoryPeriod.LAST_MONTH), 7)
        val april = time(2024, 4, 1)
        val before = storage.data.getValue(key).copyOf()
        assertTotals(read(store, TrafficHistoryPeriod.THIS_MONTH, april), 0)
        assertTotals(read(store, TrafficHistoryPeriod.LAST_MONTH, april), 7)
        assertArrayEquals(before, storage.data.getValue(key))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 5, april, emptyList()), april))
        assertTrue(storage.data.getValue(key).size < before.size)
        assertSame(TrafficHistoryRead.Unavailable, store.readAll(key, feb))
    }
    @Test fun clockAndTimezoneRegressionNeverDeleteOrCountLateData() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        store.append(l, batch(l, 1), now)
        val prior = storage.data.getValue(key).copyOf()
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2, now - 1), now))
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2, now + 1), now))
        assertNull(store.activate(scope, "UTC", now))
        assertArrayEquals(prior, storage.data.getValue(key))
        assertTotals(read(store), 7)
        val tomorrow = time(2024, 3, 2, 0)
        val fresh = store.activate(scope, zone, tomorrow)!!
        assertEquals(2L, fresh.nextSequence)
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(fresh, batch(fresh, 2, tomorrow - 1), tomorrow))
        assertArrayEquals(prior, storage.data.getValue(key))
    }
    @Test fun rustMidnightTwoDayReceiptIsAtomicAndRetryKeepsBothCivilDays() {
        val storage = Blobs()
        val store = TrafficHistoryStore(storage)
        val midnight = time(2024, 3, 1, 0)
        val baseline = midnight - 20_000
        val l = store.activate(scope, zone, baseline)!!
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l,
            batch(l, 1, baseline, emptyList(), 0), baseline))
        fun receipt(priorAt: Long, prior: List<TrafficHistoryDelta>, current: List<TrafficHistoryDelta> = rows(4, 5)) =
            TrafficHistoryBatch(l.scope, l.dataEpoch, 2, midnight + 10_000, 30_000_000_000L, zone,
                current, priorAt, prior)
        val b = receipt(midnight - 5_000, rows(2, 3))
        assertEquals(TrafficHistoryCommit.REJECTED,
            store.append(l, receipt(midnight - 21_000, rows(2, 3)), midnight + 10_000))
        assertEquals(TrafficHistoryCommit.REJECTED,
            store.append(l, receipt(midnight + 1_000, rows(2, 3)), midnight + 10_000))
        assertEquals(TrafficHistoryCommit.REJECTED,
            store.append(l, receipt(midnight - 5_000, rows(2, 3).drop(1)), midnight + 10_000))
        storage.failBefore = true
        assertEquals(TrafficHistoryCommit.UNAVAILABLE, store.append(l, b, midnight + 10_000))
        assertTotals(read(store, at = midnight + 10_000), 0)
        assertTotals(read(store, TrafficHistoryPeriod.LAST_MONTH, midnight + 10_000), 0)
        storage.failBefore = false
        storage.failAfter = true
        assertEquals(TrafficHistoryCommit.UNAVAILABLE, store.append(l, b, midnight + 10_000))
        assertEquals(TrafficHistoryCommit.REJECTED,
            store.append(l, receipt(midnight - 4_000, rows(2, 3)), midnight + 10_000))
        assertEquals(TrafficHistoryCommit.REJECTED,
            store.append(l, receipt(midnight - 5_000, rows(3, 3)), midnight + 10_000))
        storage.failAfter = false
        assertEquals(TrafficHistoryCommit.ALREADY_APPLIED,
            store.append(l, receipt(midnight - 5_000, rows(2, 3).reversed()), midnight + 60_000))
        assertEquals(2, storage.writes)
        assertTotals(read(store, at = midnight + 60_000), 4, 5)
        assertTotals(read(store, TrafficHistoryPeriod.LAST_MONTH, midnight + 60_000), 2, 3)
        store.retire(l)
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, b, midnight + 60_000))
    }
    @Test fun rustFirstWriteMayCrossMidnightOnlyInsideLeaseAndExistingAgeBoundButGoCannot() {
        val midnight = time(2024, 3, 1, 0)
        for (engine in ConnectionEngine.values()) {
            val store = fixture()
            val l = store.activate(scope.copy(engine = engine), zone, midnight - 2_000)!!
            val payload = rows(7).map {
                if (it.dimension == dims[1] && engine == ConnectionEngine.GO)
                    TrafficHistoryDelta(dims[1], "service:openai", it.upload, it.download) else it
            }
            val b = batch(l, 1, midnight - 1_000, payload)
            assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, b, midnight + 29_001))
            assertEquals(if (engine == ConnectionEngine.RUST) TrafficHistoryCommit.APPLIED else TrafficHistoryCommit.REJECTED,
                store.append(l, b, midnight + 29_000))
            if (engine == ConnectionEngine.RUST) {
                assertTotals(read(store, TrafficHistoryPeriod.LAST_MONTH, midnight + 29_000), 7)
                assertTotals(read(store, at = midnight + 29_000), 0)
            } else {
                val forged = TrafficHistoryBatch(l.scope, l.dataEpoch, 1, midnight, 1, zone,
                    emptyList(), midnight - 1_000, payload)
                assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, forged, midnight))
            }
        }
    }
    @Test fun malformedPrivateLabelsAndNonConservedAxesFailWithoutWrites() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        val bad = listOf("https://example.invalid/path?t=secret", "127.0.0.1", "abc:123", "a@b")
        for (dim in dims) for (label in bad) {
            val candidate = rows(7).map { if (it.dimension == dim) TrafficHistoryDelta(dim, label, 7, 0) else it }
            assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 1, entries = candidate), now))
        }
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 1, entries = rows(7).drop(1)), now))
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 1, entries = rows(7) + rows(7)), now))
        assertEquals(0, storage.writes)
    }
    @Test fun capacityFoldsOverflowSeparatelyFromUnknownWithoutInventingLabels() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        val all = (0 until 4095).flatMap { rows(1, 0, it) } + dims.map { TrafficHistoryDelta(it, "", 2, 0) }
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1, entries = all), now))
        val snapshot = read(store)
        for (dim in dims) {
            val rank = snapshot.rows.getValue(dim)
            assertEquals(20, rank.size)
            assertEquals(4077L, rank.single { it.kind == TrafficHistoryRankKind.OTHER }.upload)
            assertEquals(2L, rank.single { it.kind == TrafficHistoryRankKind.UNKNOWN }.upload)
            assertEquals(4097L, rank.sumOf { it.upload })
        }
        assertTrue(storage.data.getValue(key).size < 50_000)
    }
    @Test fun monthOverflowRejectsWholeTransactionAndRetainsOldBytes() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1, entries = rows(Long.MAX_VALUE)), now))
        val prior = storage.data.getValue(key).copyOf()
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2, entries = rows(1)), now))
        assertArrayEquals(prior, storage.data.getValue(key))
        assertTotals(read(store), Long.MAX_VALUE)
    }
    @Test fun corruptionCannotBeMistakenForNoHistoryOrOverwrittenByClear() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
        store.append(l, batch(l, 1), now)
        val corrupt = storage.data.getValue(key).copyOf(50)
        storage.data[key] = corrupt
        assertSame(TrafficHistoryRead.Unavailable, store.readAll(key, now))
        assertNull(store.activate(scope, zone, now))
        assertSame(TrafficHistoryClearResult.Unavailable, store.clear(key, l.dataEpoch, 1, now))
        assertArrayEquals(corrupt, storage.data.getValue(key))
    }

    @Test fun actualHostAtomicRenameAndChecksumDetectChangedBytesAfterRestart() {
        val dir = java.nio.file.Files.createTempDirectory("cmfa-traffic-test")
        try {
            val storage = object : TrafficHistoryBlobs {
                fun path(scope: TrafficHistoryScope) = dir.resolve("${scope.engine}-${scope.profileId}.trh")
                override fun read(scope: TrafficHistoryScope): ByteArray? =
                    if (java.nio.file.Files.exists(path(scope))) java.nio.file.Files.readAllBytes(path(scope)) else null
                override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) {
                    val temp = java.nio.file.Files.createTempFile(dir, "pending-", ".tmp")
                    try {
                        java.io.FileOutputStream(temp.toFile()).use { it.write(bytes); it.fd.sync() }
                        java.nio.file.Files.move(temp, path(scope), java.nio.file.StandardCopyOption.ATOMIC_MOVE,
                            java.nio.file.StandardCopyOption.REPLACE_EXISTING)
                    } finally { java.nio.file.Files.deleteIfExists(temp) }
                }
            }
            val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0); val l = store.activate(scope, zone, now)!!
            assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1), now))
            assertTotals(read(TrafficHistoryStore(storage, minWriteIntervalMillis = 0)), 7)
            val encoded = storage.read(key)!!
            val changed = encoded.copyOf().apply { this[size - 40] = (this[size - 40].toInt() xor 1).toByte() }
            storage.replace(key, changed)
            val reopened = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
            assertSame(TrafficHistoryRead.Unavailable, reopened.readAll(key, now))
            assertSame(TrafficHistoryClearResult.Unavailable, reopened.clear(key, l.dataEpoch, 1, now))
            assertArrayEquals(changed, storage.read(key))
        } finally { dir.toFile().deleteRecursively() }
    }

    @Test fun actualDefaultCadenceFencesWritesAcrossForegroundAndOwnerChanges() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage)
        val l = store.activate(scope, zone, now)!!
        assertTrue(store.canCapture(l, now, 0L))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1, entries = emptyList(), elapsed = 0), now))
        repeat(9) { tick ->
            val t = now + (tick + 1) * 3_000L
            assertFalse(store.canCapture(l, t, (tick + 1) * 3_000_000_000L))
            assertEquals(TrafficHistoryCommit.THROTTLED,
                store.append(l, batch(l, 2, t, elapsed = (tick + 1) * 3_000_000_000L), t))
        }
        assertEquals(1, storage.writes)
        assertTrue(store.canCapture(l, now + 30_000, 30_000_000_000L))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 2, now + 30_000, elapsed = 30_000_000_000L), now + 30_000))
        val next = store.activate(scope.copy(ownerEpoch = UUID(0, 9)), zone, now + 33_000)!!
        assertFalse(store.canCapture(l, now + 60_000, 60_000_000_000L))
        assertFalse(store.canCapture(next, now + 33_000, 0L))
        assertTrue(store.canCapture(next, now + 60_000, 0L))
        assertEquals(2, storage.writes)
    }
    @Test fun atomicReadAllRangeRevisionAndUtf8ConservationAreImmutable() {
        val store = fixture(); val feb = time(2024, 2, 29); val l = store.activate(scope, zone, feb)!!
        store.append(l, batch(l, 1, feb, rows(10, 2)), feb)
        val initial = ledger(store, feb)
        store.append(l, batch(l, 2, now, rows(7, 3)), now)
        val all = ledger(store)
        assertEquals(2L, all.revision); assertEquals(20240301, all.asOfCivilDay)
        val last = all.periods.getValue(TrafficHistoryPeriod.LAST_MONTH)
        assertEquals(20240201, last.firstDay); assertEquals(20240229, last.lastDay)
        assertTotals(last, 10, 2)
        assertTotals(all.periods.getValue(TrafficHistoryPeriod.THIS_MONTH), 7, 3)
        assertEquals(1L, initial.revision); assertTotals(initial.periods.getValue(TrafficHistoryPeriod.TODAY), 10, 2)
        assertSame(TrafficHistoryClearResult.Stale, store.clear(key, l.dataEpoch, initial.revision, now))
        try { (all.periods as MutableMap).clear(); fail("mutable readAll") } catch (_: UnsupportedOperationException) {}
    }
    @Test fun stableInodeOwnerLockDoesNotAdmitSecondWriter() {
        val dir = java.nio.file.Files.createTempDirectory("cmfa-owner-lock").toFile().canonicalFile
        try {
            TrafficHistoryFileLease.tryAcquire(dir)!!.use {
                assertNull(TrafficHistoryFileLease.tryAcquire(dir))
                assertTrue(java.io.File(dir, ".owner.lock").exists())
            }
            TrafficHistoryFileLease.tryAcquire(dir)!!.close()
            assertTrue(java.io.File(dir, ".owner.lock").exists())
        } finally { dir.deleteRecursively() }
    }

    @Test fun supplementaryUnicodeTieIsUnsignedUtf8AndReceiptZerosAllPeriods() {
        val store = fixture(); val l = store.activate(scope, zone, now)!!
        val sample = listOf(
            TrafficHistoryDelta(dims[0], "com.example.app", 4, 2),
            TrafficHistoryDelta(dims[1], "service:fixture", 4, 2),
            TrafficHistoryDelta(dims[2], "\uE000", 2, 1),
            TrafficHistoryDelta(dims[2], "\uD800\uDC00", 2, 1),
        )
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1, entries = sample), now))
        val all = ledger(store)
        assertEquals(listOf("\uE000", "\uD800\uDC00"), all.periods.getValue(TrafficHistoryPeriod.TODAY)
            .rows.getValue(dims[2]).map { it.label })
        val c = store.clear(key, all.dataEpoch, all.revision, now) as TrafficHistoryClearResult.Cleared
        assertEquals(all.revision + 1, c.ledger.revision)
        assertNotEquals(all.dataEpoch, c.ledger.dataEpoch)
        c.ledger.periods.values.forEach { assertTotals(it, 0) }
    }

    @Test fun clearUncertainOutcomeDoesNotClaimSuccessOrAllowClockRollback() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
        val l = store.activate(scope, zone, now)!!
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(l, batch(l, 1), now))
        val nextDay = time(2024, 3, 2)
        storage.failAfter = true
        assertSame(TrafficHistoryClearResult.Unavailable, store.clear(key, l.dataEpoch, 1, nextDay))
        storage.failAfter = false
        assertEquals(TrafficHistoryCommit.REJECTED, store.append(l, batch(l, 2), nextDay))
        assertNull(store.activate(scope, zone, now))
        assertSame(TrafficHistoryRead.Unavailable, store.readAll(key, now))
        val cleared = ledger(store, nextDay)
        assertEquals(2L, cleared.revision)
        assertNotEquals(l.dataEpoch, cleared.dataEpoch)
        assertTrue(cleared.everRecorded)
        cleared.periods.values.forEach { assertTotals(it, 0) }
    }
    @Test fun goDurableLabelsRejectRawDomainsUnknownIdsAndTamperedValidChecksum() {
        val storage = Blobs(); val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
        val go = scope.copy(engine = ConnectionEngine.GO); val goKey = TrafficHistoryScope(go.engine, go.profileId)
        val lease = store.activate(go, zone, now)!!
        fun candidate(site: String) = batch(lease, 1, entries = rows(5).map {
            if (it.dimension == dims[1]) TrafficHistoryDelta(dims[1], site, it.upload, it.download) else it
        })
        for (site in listOf("openai.com", "service:unknown_fixture", "service:OPENAI"))
            assertEquals(TrafficHistoryCommit.REJECTED, store.append(lease, candidate(site), now))
        assertEquals(0, storage.writes)
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(lease, candidate("service:openai"), now))
        assertTotals(read(store, s = goKey), 5)
        val original = storage.data.getValue(goKey)
        // Deliberately preserve all size/structure and recompute checksum:
        // the decode invariant itself, not just corruption detection, must refuse.
        for (replacement in listOf("service:zzzzzz", "example.badcom")) {
            val body = original.copyOf(original.size - 32)
            val target = "service:openai".toByteArray(Charsets.UTF_8)
            val changed = replacement.toByteArray(Charsets.UTF_8)
            assertEquals(target.size, changed.size)
            val at = (0..body.size - target.size).first { pos ->
                body.copyOfRange(pos, pos + target.size).contentEquals(target)
            }
            changed.copyInto(body, at)
            storage.data[goKey] = body + java.security.MessageDigest.getInstance("SHA-256").digest(body)
            val reopened = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
            assertSame(TrafficHistoryRead.Unavailable, reopened.readAll(goKey, now))
            assertNull(reopened.activate(go, zone, now))
        }
        storage.data[goKey] = original
        val fresh = store.activate(go.copy(ownerEpoch = UUID(0, 99)), zone, now)!!
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(fresh, batch(fresh, 1, entries = rows(2).map {
            if (it.dimension == dims[1]) TrafficHistoryDelta(dims[1], "", it.upload, it.download) else it
        }), now))
        assertTotals(read(store, s = goKey), 7)
        // Rust verified-PSL input contract remains unchanged.
        val rust = store.activate(scope, zone, now)!!
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(rust, batch(rust, 1, entries = rows(3)), now))
        assertTotals(read(store), 3)
    }

}
