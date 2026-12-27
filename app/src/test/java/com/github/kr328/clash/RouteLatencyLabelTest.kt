package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteLatencyLabel
import org.junit.Assert.assertEquals
import org.junit.Test

class RouteLatencyLabelTest {
    @Test fun onlyDirectTransportResultsShowNumbers() {
        assertEquals(RouteLatencyLabel.Numeric, RouteLatencyLabel.from(false, 24, "tcp", "measured"))
        assertEquals(RouteLatencyLabel.Numeric, RouteLatencyLabel.from(false, 40, "quic", "measured"))
        assertEquals(RouteLatencyLabel.Hidden, RouteLatencyLabel.from(true, 24, "tcp", "measured"))
        assertEquals(RouteLatencyLabel.Unknown, RouteLatencyLabel.from(false, 24, "url", "measured"))
        assertEquals(RouteLatencyLabel.Unknown, RouteLatencyLabel.from(false, 0, "tcp", "measured"))
        assertEquals(RouteLatencyLabel.Unknown, RouteLatencyLabel.from(false, 0xffff, "quic", "measured"))
    }

    @Test fun absenceAndFailedProbeRemainDistinct() {
        assertEquals(RouteLatencyLabel.Failed, RouteLatencyLabel.from(false, 0xffff, "", "failed"))
        assertEquals(RouteLatencyLabel.Pending, RouteLatencyLabel.from(false, 0xffff, "", "pending"))
        assertEquals(RouteLatencyLabel.Unsupported, RouteLatencyLabel.from(false, 0xffff, "", "unsupported"))
        assertEquals(RouteLatencyLabel.Unknown, RouteLatencyLabel.from(false, 0xffff, "", "unknown"))
    }

    @Test fun missingOrContradictoryMetadataDoesNotBecomeAValidMeasurement() {
        assertEquals(RouteLatencyLabel.Unknown, RouteLatencyLabel.from(false, 24, "tcp", ""))
        assertEquals(RouteLatencyLabel.Unknown, RouteLatencyLabel.from(false, 0xffff, "", ""))
        assertEquals(RouteLatencyLabel.Unsupported, RouteLatencyLabel.from(false, 24, "tcp", "unsupported"))
        assertEquals(RouteLatencyLabel.Pending, RouteLatencyLabel.from(false, 24, "tcp", "pending"))
    }

    @Test fun directActionsAreNotRemoteNodesAndTemporaryUnavailabilityIsNotUnsupported() {
        for (type in listOf("Direct", "Reject", "RejectDrop", "Compatible", "Pass", "PassRule", "Rematch", "Dns")) {
            assertEquals(RouteLatencyLabel.Hidden, RouteLatencyLabel.from(false, 0xffff, "", "unsupported", type))
        }
        assertEquals(RouteLatencyLabel.Unavailable, RouteLatencyLabel.from(false, 0xffff, "", "unavailable", "AnyTLS"))
        assertEquals(RouteLatencyLabel.Unsupported, RouteLatencyLabel.from(false, 0xffff, "", "unsupported", "AnyTLS"))
    }
}
