package com.github.kr328.clash

import com.github.kr328.clash.design.component.NodeShareQrEncoder
import com.github.kr328.clash.design.component.SubscriptionQrReader
import com.github.kr328.clash.design.model.NodeShareImport
import org.junit.Assert.*
import org.junit.Test

class SubscriptionQrReaderTest {
    @Test fun sharedSubscriptionQrRoundTripsWithoutContactingNetwork() {
        val url = "https://config.example.invalid/test?token=fixture-not-a-secret"
        val code = requireNotNull(NodeShareQrEncoder.encodeSubscription(url))
        assertEquals(SubscriptionQrReader.Result.Subscription(url),
            SubscriptionQrReader.decode(code.width,code.height,code.argb))
        code.argb.fill(0)
        val wrapper = "clash://install-config?url=https%3A%2F%2Fconfig.example.invalid%2Ftest"
        assertEquals(SubscriptionQrReader.Result.Subscription("https://config.example.invalid/test"),SubscriptionQrReader.classify(wrapper))
    }

    // Same canonical shapes as the native encodeNodeURI/encodeRustNodeURI
    // fixtures, not a credential or live node. Reading never imports.
    @Test fun canonicalNodeQrRoundTripsAndEngineGateKeepsExactBytes() {
        val fixtures = linkedMapOf(
            "hysteria2://fixture%3A%40%2F%E5%AF%86@[2001:db8::1]:443?alpn=h3&down=20+Mbps&sni=example.invalid&up=10+Mbps#Shared%20node" to NodeShareImport.Protocol.Hy2,
            "anytls://fixture%3A%40%2F%23%3F%E5%AF%86@example.invalid:8443?sni=example.invalid#Shared%20node" to NodeShareImport.Protocol.AnyTls,
            "vless://00000000-0000-4000-8000-000000000001@example.invalid:443?encryption=none&flow=xtls-rprx-vision&fp=chrome&packetEncoding=xudp&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&security=reality&sid=12&sni=example.invalid&type=tcp#Shared%20node" to NodeShareImport.Protocol.Vless,
        )
        for ((fixture, protocol) in fixtures) {
            val code = requireNotNull(NodeShareQrEncoder.encode(fixture))
            val result = SubscriptionQrReader.decode(code.width,code.height,code.argb)
            assertEquals(SubscriptionQrReader.Result.Node(fixture,protocol), result)
            assertEquals("Node(redacted)",result.toString())
            assertArrayEquals((fixture+"\n").toByteArray(),NodeShareImport.bytes(fixture,protocol,false))
            if (protocol == NodeShareImport.Protocol.Vless) assertNull(NodeShareImport.bytes(fixture,protocol,true))
            else assertArrayEquals((fixture+"\n").toByteArray(),NodeShareImport.bytes(fixture,protocol,true))
            assertNull(NodeShareQrEncoder.encodeSubscription(fixture))
            code.argb.fill(0)
        }
    }

    @Test fun unsupportedNodeOrAmbiguousCredentialsNeverBecomesLocalDraftBytes() {
        for (raw in listOf(
            "anytls://fixture@node.example.invalid:443?security=tls",
            "anytls://username:password@example.invalid:443#Shared%20node",
            "anytls://fixture@example.invalid:443?unknown=ignored#Shared%20node",
            "anytls://fixture@example.invalid:443?insecure=1#Shared%20node",
            "anytls://fixture@example.invalid:443?sni=a&sni=b#Shared%20node",
            "anytls://fixture@example.invalid:443/path#Shared%20node",
            "hysteria2://fixture@example.invalid:443?obfs=salamander#Shared%20node",
            "vless://00000000-0000-4000-8000-000000000001@example.invalid:443?security=reality&type=tcp&packetEncoding=xudp&fp=chrome#Shared%20node",
        )) {
            assertEquals(SubscriptionQrReader.Result.NodeUnsupported,SubscriptionQrReader.classify(raw))
            assertNull(NodeShareImport.bytes(raw,NodeShareImport.Protocol.AnyTls,false))
        }
        val advanced = "hysteria2://fixture@example.invalid:443?obfs=salamander&obfs-password=fixture#Shared%20node"
        assertTrue(NodeShareImport.supports(advanced,NodeShareImport.Protocol.Hy2,false))
        assertFalse(NodeShareImport.supports(advanced,NodeShareImport.Protocol.Hy2,true))
        assertFalse(NodeShareImport.supports("anytls://fixture@example.invalid:443?hpkp=fixture#Shared%20node",
            NodeShareImport.Protocol.AnyTls,true))
    }

    @Test fun rejectsWifiUnsafeUrlsAmbiguousWrappersAndOversizedImages() {
        for (raw in listOf("WIFI:T:WPA;S:fixture;P:fixture;;","http://config.example.invalid",
            "https://fixture@config.example.invalid/path","file:///config.yaml",
            "clash://install-config?url=https%3A%2F%2Fa.example.invalid&url=https%3A%2F%2Fb.example.invalid",
            "https://config.example.invalid/\n","x".repeat(16385)))
            assertEquals(raw.take(30), SubscriptionQrReader.Result.Invalid,SubscriptionQrReader.classify(raw))
        assertEquals(SubscriptionQrReader.Result.Invalid,SubscriptionQrReader.decode(2049,2049,IntArray(1)))
        assertEquals(SubscriptionQrReader.Result.Invalid,SubscriptionQrReader.decode(128,128,IntArray(2)))
    }

    @Test fun ambiguousPhotoIsRejectedRatherThanImportingOneArbitraryCode() {
        val a=requireNotNull(NodeShareQrEncoder.encodeSubscription("https://a.example.invalid",320))
        val b=requireNotNull(NodeShareQrEncoder.encodeSubscription("https://b.example.invalid",320))
        val w=704; val h=384; val image=IntArray(w*h){0xffffffff.toInt()}
        for(y in 0 until 320) {
            a.argb.copyInto(image,(y+32)*w+16,y*320,(y+1)*320)
            b.argb.copyInto(image,(y+32)*w+368,y*320,(y+1)*320)
        }
        assertEquals(SubscriptionQrReader.Result.Invalid,SubscriptionQrReader.decode(w,h,image))
    }
}
