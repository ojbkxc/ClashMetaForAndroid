package com.github.kr328.clash

import com.github.kr328.clash.design.component.NodeShareQrEncoder
import com.google.zxing.BinaryBitmap
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import org.junit.Assert.*
import org.junit.Test

class NodeShareQrEncoderTest {
    @Test fun generatedPixelsDecodeLocallyToExactSyntheticUri() {
        val fixture = "vless://fixture@example.invalid:443?security=tls#Shared%20node"
        val image = checkNotNull(NodeShareQrEncoder.encode(fixture))
        val source = RGBLuminanceSource(image.width, image.height, image.argb)
        val decoded = QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source)))
        assertEquals(fixture, decoded.text)
    }

    @Test fun unsupportedOrOversizedInputDoesNotProduceFakeQr() {
        assertNull(NodeShareQrEncoder.encode("https://example.invalid"))
        assertNull(NodeShareQrEncoder.encode("anytls://fixture@example.invalid:443?text=" + "a".repeat(10000)))
        assertNull(NodeShareQrEncoder.encode("anytls://fixture@example.invalid:443", 1))
    }
}
