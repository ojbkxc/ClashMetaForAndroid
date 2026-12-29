package com.github.kr328.clash

import com.github.kr328.clash.design.component.NodeShareQrEncoder
import com.github.kr328.clash.design.component.SubscriptionQrReader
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

    @Test fun nodeQrIsNotMistakenForSubscriptionAndDoesNotTriggerImport() {
        val fixture = "anytls://fixture@node.example.invalid:443?security=tls"
        val code = requireNotNull(NodeShareQrEncoder.encode(fixture))
        assertEquals(SubscriptionQrReader.Result.NodeUnsupported,
            SubscriptionQrReader.decode(code.width,code.height,code.argb))
        assertNull(NodeShareQrEncoder.encodeSubscription(fixture))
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
