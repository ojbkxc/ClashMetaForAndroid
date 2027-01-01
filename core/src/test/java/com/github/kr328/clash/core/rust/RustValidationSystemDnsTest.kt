package com.github.kr328.clash.core.rust

import org.junit.Assert.*
import org.junit.Test

class RustValidationSystemDnsTest {
    @Test fun coldSnapshotInstalledOnlyDuringValidation() {
        val writes = mutableListOf<List<String>>()
        val result = withRustValidationSystemDns(emptyList(), false, { listOf("192.0.2.53") }, { writes += it }) {
            assertEquals(listOf(listOf("192.0.2.53")), writes)
            0
        }
        assertEquals(0, result)
        assertEquals(listOf(listOf("192.0.2.53"), emptyList<String>()), writes)
    }
    @Test fun knownEmptyLiveObserverMustNotUseColdSnapshot() {
        val writes = mutableListOf<List<String>>()
        withRustValidationSystemDns(emptyList(), true, { error("must not query cold network") }, { writes += it }) { -5 }
        assertEquals(listOf(emptyList<String>()), writes)
    }
    @Test fun liveObserverDnsPreserved() {
        val writes = mutableListOf<List<String>>()
        withRustValidationSystemDns(listOf("192.0.2.53"), true, { error("must not query cold network") }, { writes += it }) { 0 }
        assertEquals(listOf(listOf("192.0.2.53")), writes)
    }
    @Test fun nativeValidationFailureStillRestores() {
        val writes = mutableListOf<List<String>>()
        val actual = withRustValidationSystemDns(emptyList(), false, { listOf("192.0.2.53") }, { writes += it }) { -5 }
        assertEquals(-5, actual)
        assertEquals(listOf(listOf("192.0.2.53"), emptyList<String>()), writes)
    }
    @Test fun thrownValidationStillRestoresAndPropagates() {
        val writes = mutableListOf<List<String>>()
        val primary = IllegalStateException("fixture")
        val caught = runCatching { withRustValidationSystemDns(emptyList(), false, { listOf("192.0.2.53") }, { writes += it }) { throw primary } }.exceptionOrNull()
        assertSame(primary, caught)
        assertEquals(listOf(listOf("192.0.2.53"), emptyList<String>()), writes)
    }
    @Test fun unavailableSnapshotNeverSynthesizesServers() {
        val writes = mutableListOf<List<String>>()
        withRustValidationSystemDns(emptyList(), false, { emptyList() }, { writes += it }) { 0 }
        assertEquals(listOf(emptyList<String>()), writes)
    }
}
