package com.github.kr328.clash.service

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import java.util.UUID
import org.junit.Assert.assertEquals
import org.junit.Test

class RustHomeTrafficReadTest {
    private val profile = UUID(0, 1)
    private val scope = ConnectionScope(ConnectionEngine.RUST, profile, UUID(0, 2), 7L)

    @Test fun stableActualScopeReadsExactlyOnceAndKeepsEitherDirection() {
        for (sample in listOf(42L, 42L shl 32, (0x80000064L shl 32) or 4L, 0L)) {
            var scopeReads = 0
            var runningReads = 0
            var nativeReads = 0
            assertEquals(sample, RustHomeTrafficRead.sample(profile.toString(), 7L,
                { scopeReads++; scope }, { runningReads++; true }, { nativeReads++; sample }))
            assertEquals(2, scopeReads)
            assertEquals(2, runningReads)
            assertEquals(1, nativeReads)
        }
    }

    @Test fun unsupportedProfileGenerationAndMissingOrNonRustScopeNeverRead() {
        fun verify(id: String, generation: Long, current: ConnectionScope?) =
            assertEquals(RUST_HOME_TRAFFIC_UNAVAILABLE, RustHomeTrafficRead.sample(id, generation, { current }, { true },
                { error("unverified native read") }))
        verify("", 7L, scope)
        verify(profile.toString(), 0L, scope)
        verify(UUID(0, 3).toString(), 7L, scope)
        verify(profile.toString(), 8L, scope)
        verify(profile.toString(), 7L, null)
        verify(profile.toString(), 7L, scope.copy(engine = ConnectionEngine.GO))
    }

    @Test fun sameGenerationReplacementOwnerProfileOrReloadNeverPublishOldValue() {
        val stale = listOf(null, scope.copy(ownerEpoch = UUID(0, 4)),
            scope.copy(profileId = UUID(0, 5)), scope.copy(generation = 8L),
            scope.copy(engine = ConnectionEngine.GO))
        for (after in stale) {
            var current: ConnectionScope? = scope
            assertEquals(RUST_HOME_TRAFFIC_UNAVAILABLE, RustHomeTrafficRead.sample(profile.toString(), 7L, { current }, { true },
                { current = after; 123L }))
        }
    }

    @Test fun stoppedBeforeOrAfterReadAndMissingCounterAreHidden() {
        assertEquals(RUST_HOME_TRAFFIC_UNAVAILABLE, RustHomeTrafficRead.sample(profile.toString(), 7L, { scope }, { false },
            { error("stopped native read") }))
        var running = true
        assertEquals(RUST_HOME_TRAFFIC_UNAVAILABLE, RustHomeTrafficRead.sample(profile.toString(), 7L, { scope }, { running },
            { running = false; 123L }))
        assertEquals(RUST_HOME_TRAFFIC_UNAVAILABLE, RustHomeTrafficRead.sample(profile.toString(), 7L, { scope }, { true }, { null }))
    }
}
