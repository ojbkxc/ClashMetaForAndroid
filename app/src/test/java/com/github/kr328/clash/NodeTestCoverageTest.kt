package com.github.kr328.clash

import com.github.kr328.clash.design.NodeTestCoverage
import com.github.kr328.clash.design.model.RouteLatencyLabel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.assertFalse
import org.junit.Test

class NodeTestCoverageTest {
    @Test fun mixedPageDoesNotCountFailuresOrUnsupportedAsMeasured() {
        val value = NodeTestCoverage.from(sequenceOf(
            RouteLatencyLabel.Failed, RouteLatencyLabel.Numeric, RouteLatencyLabel.Pending,
            RouteLatencyLabel.Numeric, RouteLatencyLabel.Unknown, RouteLatencyLabel.Unsupported, RouteLatencyLabel.Unavailable, RouteLatencyLabel.Hidden
        ))
        assertEquals(NodeTestCoverage(2, 1, 1, 1, 1, 1), value)
        assertEquals(7, value.total)
        assertTrue(value.canProbe)
    }

    @Test fun emptyGroupHasNoInventedMeasurements() {
        assertEquals(0, NodeTestCoverage.from(emptySequence()).total)
    }

    @Test fun unavailableUnknownAndLocalActionsDoNotStartMeaninglessProbes() {
        assertFalse(NodeTestCoverage.from(sequenceOf(RouteLatencyLabel.Hidden, RouteLatencyLabel.Unavailable,
            RouteLatencyLabel.Unsupported, RouteLatencyLabel.Unknown)).canProbe)
        assertTrue(NodeTestCoverage.from(sequenceOf(RouteLatencyLabel.Pending)).canProbe)
    }
}
