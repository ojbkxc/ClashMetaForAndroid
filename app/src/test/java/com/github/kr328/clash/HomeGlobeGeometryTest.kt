package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeGlobeGeometry
import com.github.kr328.clash.design.model.HomeGlobeGeometry.Scene
import java.util.Locale
import kotlin.math.abs
import org.junit.Assert.*
import org.junit.Test

class HomeGlobeGeometryTest {
    private val globe = HomeGlobeGeometry

    private fun pointsInside(data: FloatArray) {
        assertEquals(0, data.size % 2)
        for (i in data.indices step 2) {
            val x = data[i]; val y = data[i + 1]
            assertTrue("Nonfinite point", x.isFinite() && y.isFinite())
            assertTrue("Point outside unit disk: $x,$y", x*x+y*y <= 1.00001f)
        }
    }

    private fun bounds(s: Scene) {
        assertTrue(s.markers.size <= globe.MAX_MARKERS)
        assertTrue(s.arcCount <= globe.MAX_ARCS)
        assertTrue(s.particleCount <= globe.MAX_PARTICLES)
        assertTrue(s.landPointCount in 1..744)
        assertEquals(0, s.gridSegments.size % 4)
        assertEquals(0, s.arcSegments.size % 4)
        pointsInside(s.landPoints)
        pointsInside(s.gridSegments)
        pointsInside(s.arcSegments)
        for ((i, a) in s.markers.withIndex()) {
            assertTrue(a.count > 0)
            assertTrue(a.x*a.x+a.y*a.y <= 1f)
            for (b in s.markers.drop(i + 1)) {
                val dx = a.x - b.x
                val dy = a.y - b.y
                assertTrue("Overlapping markers", dx*dx+dy*dy >=
                    globe.MIN_MARKER_SEPARATION*globe.MIN_MARKER_SEPARATION - 1.1e-6f)
            }
        }
    }

    @Test fun allIsoHaveFiniteRealOfflineRepresentativePoints() {
        val codes = globe.regionCodes()
        assertEquals(249, codes.size)
        assertEquals(Locale.getISOCountries().toSet(), codes.toSet())
        for (code in codes) {
            val p = globe.coordinate(code)!!
            assertTrue(p.latitude in -90f..90f)
            assertTrue(p.longitude in -180f..180f)
        }
        val hk = globe.coordinate("HK")!!
        val tw = globe.coordinate("TW")!!
        val mo = globe.coordinate("MO")!!
        val us = globe.coordinate("US")!!
        assertTrue(abs(hk.latitude - 22.45f) < .02f && abs(hk.longitude - 114.10f) < .02f)
        assertTrue(abs(tw.latitude - 23.65f) < .02f && abs(tw.longitude - 120.87f) < .02f)
        assertTrue(abs(mo.latitude - 22.13f) < .02f && abs(mo.longitude - 113.56f) < .02f)
        assertTrue(us.latitude in 25f..50f && us.longitude in -126f..-65f)
        assertNotNull(globe.coordinate("UM"))
        assertNull(globe.coordinate("not-a-country"))
        assertNull(globe.coordinate("ZZ"))
        assertNull(globe.coordinate("XK"))
    }

    @Test fun currentCenterAndNearbyHongKongTaiwanMacaoNeverOverlap() {
        val requested = listOf("HK", "TW", "MO", "CN", "JP", "SG", "US")
        for (current in listOf("HK", "TW", "MO", "CN", "US")) {
            val s = globe.build(current, requested)
            bounds(s)
            assertEquals(globe.coordinate(current), s.center)
            val chosen = s.markers.single { it.isCurrent }
            assertEquals(listOf(current), chosen.regionIds)
            assertEquals(0f, chosen.x, 0f)
            assertEquals(0f, chosen.y, 0f)
            assertEquals(requested.toSet(), s.markers.flatMap { it.regionIds }.toSet())
            assertTrue(s.arcCount > 0)
        }
    }

    @Test fun all249AcrossRepresentativeCentersNoLostOrDuplicatedRegionAndBoundsHold() {
        val codes = globe.regionCodes()
        // Include near poles, major continents, dense nearby regions and
        // every possible current center to exercise wrap and antipodes.
        for (current in codes) {
            val s = globe.build(current, codes)
            bounds(s)
            val ids = s.markers.flatMap { it.regionIds }
            assertEquals("lost or duplicated for $current", codes.size, ids.size)
            assertEquals(codes.toSet(), ids.toSet())
            assertEquals(listOf(current), s.markers.single { it.isCurrent }.regionIds)
            assertTrue(s.markers.any { it.isRear })
            assertEquals(codes.size, s.regionCount)
        }
    }

    @Test fun unknownDoesNotInventActiveNodeOrTrafficPathAndDuplicatesAreCollapsed() {
        val empty = globe.build(null, listOf("ZZ", "?", "", "HK/TW"))
        bounds(empty)
        assertTrue(empty.markers.isEmpty())
        assertNull(empty.centerRegion)
        assertEquals(0, empty.regionCount)
        assertEquals(0, empty.particleCount)
        assertTrue(empty.arcSegments.isEmpty())
        val s = globe.build("ZZ", listOf("HK", "hk", "HK", "TW", "unknown"))
        bounds(s)
        assertEquals(2, s.regionCount)
        assertEquals(setOf("HK", "TW"), s.markers.flatMap { it.regionIds }.toSet())
        assertFalse(s.markers.any { it.isCurrent })
        assertTrue(s.arcSegments.isEmpty())
        assertEquals(0, s.writeParticlePositions(0.3f, FloatArray(0)))
    }

    @Test fun allVsFrontViewClearlyMarksRearHemisphereAndNeutralCenter() {
        val codes = globe.regionCodes()
        val all = globe.build("JP", codes, showAllRegions = true)
        val front = globe.build("JP", codes, showAllRegions = false)
        assertTrue(all.markers.any { it.isRear })
        assertFalse(front.markers.any { it.isRear })
        assertTrue(front.markers.sumOf { it.count } < all.markers.sumOf { it.count })
        for (back in all.markers.filter { it.isRear }) {
            assertEquals(.93f * .93f, back.x*back.x+back.y*back.y, 1e-5f)
        }
        val overview = globe.build(null, codes)
        bounds(overview)
        assertNull(overview.centerRegion)
        assertEquals(codes.toSet(), overview.markers.flatMap { it.regionIds }.toSet())
        assertTrue(overview.arcSegments.isEmpty())
    }

    @Test fun geometryDeterministicOnInputOrderAndCachedParticleWriterUsesCallerBuffer() {
        val codes = globe.regionCodes()
        val first = globe.build("HK", codes)
        val second = globe.build("hk", codes.reversed() + listOf("HK", "INVALID"))
        assertEquals(first.center, second.center)
        assertEquals(first.markers, second.markers)
        assertArrayEquals(first.landPoints, second.landPoints, 0f)
        assertArrayEquals(first.gridSegments, second.gridSegments, 0f)
        assertArrayEquals(first.arcSegments, second.arcSegments, 0f)
        val out = FloatArray(globe.MAX_PARTICLES * 2 + 2) { -99f }
        val snapshot = first.arcSegments.copyOf()
        for (frame in 0 until 10000) {
            val n = first.writeParticlePositions(frame / 60f, out)
            assertEquals(first.particleCount, n)
            for (i in 0 until n * 2 step 2) {
                val x = out[i]; val y = out[i+1]
                assertTrue(x.isFinite() && y.isFinite() && x*x + y*y <= 1.00001f)
            }
            assertEquals(-99f, out[out.size - 1], 0f)
        }
        val outA = FloatArray(first.particleCount * 2)
        val outB = FloatArray(first.particleCount * 2)
        first.writeParticlePositions(.25f, outA)
        first.writeParticlePositions(10.25f, outB)
        assertArrayEquals(outA, outB, 1e-5f)
        first.writeParticlePositions(Float.NaN, outA)
        first.writeParticlePositions(0f, outB)
        assertArrayEquals(outA, outB, 0f)
        assertArrayEquals(snapshot, first.arcSegments, 0f)
    }
}
