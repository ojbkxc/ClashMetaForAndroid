package com.github.kr328.clash

import com.github.kr328.clash.core.util.*
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test

class HomeTrafficReadingsTest {
    private fun formatted(n: Double, unit: String) =
        String.format(Locale.getDefault(), "%.2f %s", n, unit)

    @Test fun displaysMeasuredZeroAndOneDirectionalTraffic() {
        assertEquals("0 B", 0L.trafficUpload())
        assertEquals("0 B", 0L.trafficDownload())
        assertEquals("0 B", 7L.trafficUpload())
        assertEquals("7 B", 7L.trafficDownload())
    }

    @Test fun decodesNativeBoundaryAndSmallRawCounterIndependently() {
        val packed = ((1L.shl(30) or 100L) shl 32) or 7L
        assertEquals(formatted(1.0, "KiB"), packed.trafficUpload())
        assertEquals("7 B", packed.trafficDownload())
        assertEquals(formatted(1031.0 / 1024, "KiB"), packed.trafficTotal())
    }

    @Test fun promotesExactBinaryBoundaryWithoutLosingBothCounterTags() {
        val packed = ((2L.shl(30) or 100L) shl 32) or (3L.shl(30) or 100L)
        assertEquals(formatted(1.0, "MiB"), packed.trafficUpload())
        assertEquals(formatted(1.0, "GiB"), packed.trafficDownload())
    }
}
