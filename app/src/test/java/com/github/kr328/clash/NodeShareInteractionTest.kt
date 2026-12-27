package com.github.kr328.clash

import com.github.kr328.clash.design.model.NodeShareInteraction
import com.github.kr328.clash.design.model.NodeShareUri
import org.junit.Assert.*
import org.junit.Test

class NodeShareInteractionTest {
    private fun target(id: String = "opaque-id", epoch: Long = 1) =
        NodeShareInteraction.Target(0, epoch, "node", id, "")

    @Test fun onlyVerifiedPositiveConfirmationCanExportExactlyOnce() {
        val flow = NodeShareInteraction()
        val session = flow.begin(target())
        assertFalse(flow.canShare(session))
        assertNull(flow.confirm(session))
        assertTrue(flow.resolve(session, "capability"))
        assertTrue(flow.canShare(session))
        assertEquals("capability", flow.confirm(session))
        assertNull(flow.confirm(session))
        assertTrue(flow.canReveal(session))
        flow.cancel(session)
        assertFalse(flow.canReveal(session))
    }

    @Test fun unavailableOrEmptyIdentityNeverEnablesShare() {
        val flow = NodeShareInteraction()
        val denied = flow.begin(target())
        assertTrue(flow.resolve(denied, ""))
        assertFalse(flow.canShare(denied))
        val noId = flow.begin(target(""))
        assertTrue(flow.resolve(noId, "unexpected"))
        assertNull(flow.confirm(noId))
    }

    @Test fun replacementOrCancellationDiscardsLateCapabilityAndExport() {
        val flow = NodeShareInteraction()
        val old = flow.begin(target(epoch = 1))
        val next = flow.begin(target(epoch = 2))
        assertFalse(flow.resolve(old, "late"))
        assertTrue(flow.resolve(next, "valid"))
        assertNotNull(flow.confirm(next))
        flow.cancel()
        assertFalse(flow.canReveal(next))
        assertNull(flow.confirm(next))
    }

    @Test fun acceptsOnlyBackendSupportedUrisWithRealHostPortAndAuthentication() {
        for (uri in listOf("vless://fixture@example.invalid:443#Shared%20node",
            "hysteria2://fixture@example.invalid:443#Shared%20node",
            "anytls://fixture@[2001:db8::1]:443#Shared%20node")) assertTrue(NodeShareUri.valid(uri))
        for (uri in listOf("", "https://example.invalid", "file:///tmp/test", "vless://example.invalid:443",
            "vless://fixture@example.invalid", "vless://fixture@example.invalid:443\n")) assertFalse(NodeShareUri.valid(uri))
    }
}
