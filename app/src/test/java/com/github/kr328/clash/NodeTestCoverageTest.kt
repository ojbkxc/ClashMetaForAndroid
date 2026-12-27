package com.github.kr328.clash

import com.github.kr328.clash.design.NodeTestCoverage
import org.junit.Assert.assertEquals
import org.junit.Test

class NodeTestCoverageTest {
    @Test fun mixedPageDoesNotCountFailuresOrUnsupportedAsMeasured() {
        val value = NodeTestCoverage.from(sequenceOf("failed", "measured", "pending", "measured", "", "unsupported"))
        assertEquals(NodeTestCoverage(2, 1, 1, 2), value)
        assertEquals(6, value.total)
    }

    @Test fun emptyGroupHasNoInventedMeasurements() {
        assertEquals(0, NodeTestCoverage.from(emptySequence()).total)
    }
}
