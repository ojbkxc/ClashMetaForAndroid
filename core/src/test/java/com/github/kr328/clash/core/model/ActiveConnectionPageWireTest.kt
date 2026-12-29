package com.github.kr328.clash.core.model

import kotlinx.serialization.json.Json
import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class ActiveConnectionPageWireTest {
    private fun id(n: Int) = UUID(0, n.toLong())
    @Test fun realTypedSerializationCarriesOnlyBoundedPageAndExplicitStates() {
        val scope = ConnectionScope(ConnectionEngine.RUST, id(1), id(2), 5L)
        val sample = (ActiveConnectionSnapshot.create(ConnectionSampleToken(scope, id(3), 10),
            scope, ConnectionDetailCapabilities(true, true, true, true, false, true), true,
            listOf(ConnectionObservation(id(4), "com.fixture.app", 999,
                ConnectionDestination(ConnectionDestinationKind.DOMAIN, "fixture.test"),
                ConnectionRuleHit("DOMAIN", "fixture.test"), counters = ConnectionCounters(7, 11))))
        { _, _ -> false } as ConnectionSnapshotResult.Available).snapshot
        val wire = ActiveConnectionPageWire.fromPage(id(5).toString(), 0, sample.page(scope))
        val encoded = Json.encodeToString(ActiveConnectionPageWire.serializer(), wire)
        val decoded = Json.decodeFromString(ActiveConnectionPageWire.serializer(), encoded)
        assertEquals(wire, decoded)
        assertEquals(ActiveConnectionPageWire.FieldState.UNKNOWN, decoded.rows.single().appState)
        assertEquals(ActiveConnectionPageWire.FieldState.UNSUPPORTED, decoded.rows.single().chainState)
        assertEquals("fixture.test", decoded.rows.single().destination)
        assertFalse(decoded.toString().contains("fixture.test"))
        assertFalse(decoded.rows.single().toString().contains("fixture.test"))
        assertTrue(encoded.toByteArray().size < ActiveConnectionPageWire.MAX_PARCEL_BYTES)
    }
    @Test fun invalidNonAvailableRowsRejectedAndStaleNoSensitiveData() {
        val result = ActiveConnectionPageWire.fromPage(id(5).toString(),0,ActiveConnectionsPage.Stale)
        assertEquals(ActiveConnectionPageWire.Status.STALE, result.status)
        assertTrue(result.rows.isEmpty())
        assertNull(result.nextOffset)
    }
}
