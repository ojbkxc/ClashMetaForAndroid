package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.module.NetworkSelection
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NodeProbeSelectionTest {
    @Test fun validationPrefersAWorkingCandidateButDoesNotDisqualifyTheOnlyPhysicalPath() {
        val paths = NetworkSelection<String>()
        paths.available("wifi", 0, false, emptyList())
        val wifi = paths.best()
        assertTrue(paths.isProbePath(wifi))
        paths.available("cell", 4, true, emptyList())
        assertFalse(paths.isProbePath(wifi))
        assertTrue(paths.isProbePath(paths.best()))
        paths.lost("cell")
        assertFalse(paths.isProbePath(wifi))
        assertTrue(paths.isProbePath(paths.best()))
    }

    @Test fun onlyCurrentKnownNonLosingGenerationMayProbe() {
        val paths = NetworkSelection<String>()
        paths.available("wifi", 0, false, emptyList())
        assertTrue(paths.isProbePath(paths.best()))
        paths.capabilities("wifi", 0, true)
        val wifi = paths.best()
        assertTrue(paths.isProbePath(wifi))
        paths.available("cell", 4, true, emptyList())
        paths.losing("wifi")
        assertFalse(paths.isProbePath(wifi))
        val cell = paths.best()
        assertTrue(paths.isProbePath(cell))
        paths.lost("wifi")
        paths.available("wifi", 0, true, emptyList())
        assertFalse(paths.isProbePath(wifi))
        assertFalse(paths.isProbePath(cell))
        assertTrue(paths.isProbePath(paths.best()))
        paths.capabilities("wifi", null, false)
        assertFalse(paths.isProbePath(wifi))
        paths.lost("cell")
        assertFalse(paths.isProbePath(paths.best()))
        paths.available("unknown", 20, true, emptyList())
        assertFalse(paths.isProbePath(paths.best()))
    }
}
