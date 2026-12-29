package com.github.kr328.clash
import com.github.kr328.clash.design.model.HomeGlobeGeometry
import com.github.kr328.clash.design.model.HomeGlobeSphere
import com.github.kr328.clash.design.model.HomeGlobeTextureOverlay
import org.junit.Assert.*
import org.junit.Test

class HomeGlobeTextureOverlayTest {
    @Test fun all249CentersKeepEveryActualRegionAndSeparateRearFromFront(){
        val ids=HomeGlobeGeometry.regionCodes()
        for(id in ids){
            val scene=HomeGlobeGeometry.build(id,ids,includeLegacySurface=false)
            val camera=HomeGlobeSphere.Camera(scene.center.latitude.toDouble(),scene.center.longitude.toDouble())
            val overlay=HomeGlobeTextureOverlay.build(scene)
            val all=overlay.markers.flatMap{it.regionIds}
            assertEquals(ids.size,all.size);assertEquals(ids.toSet(),all.toSet())
            assertTrue(overlay.markers.size<=HomeGlobeGeometry.MAX_MARKERS)
            assertTrue(overlay.arcs.size<=HomeGlobeTextureOverlay.maxArcs)
            assertTrue(overlay.markers.any{it.isRear})
            assertEquals(id,overlay.markers.single{it.isCurrent}.regionIds.single())
            assertTrue(scene.landPoints.isEmpty());assertTrue(scene.gridSegments.isEmpty())
            for(m in overlay.markers){
                for(code in m.regionIds){
                    val c=HomeGlobeGeometry.coordinate(code)!!
                    val p=camera.project(c.latitude.toDouble(),c.longitude.toDouble())!!
                    if(kotlin.math.abs(p.depth)>1e-6) assertEquals(p.depth<0,m.isRear)
                }
            }
            val points=FloatArray(overlay.particleCount*2)
            repeat(12){
                assertEquals(overlay.particleCount,overlay.writeParticles(it/12f,points))
                for(p in points.indices step 2)assertTrue(points[p]*points[p]+points[p+1]*points[p+1]<=1f)
            }
        }
    }
    @Test fun disconnectedStillShowsActualCatalogButCannotInventActivity(){
        for(id in listOf(null,"ZZ","unknown")){
            val ids=listOf("HK","JP","US")
            val scene=HomeGlobeGeometry.build(id,ids,includeLegacySurface=false)
            val overlay=HomeGlobeTextureOverlay.build(scene)
            assertEquals(ids.toSet(),overlay.markers.flatMap{it.regionIds}.toSet())
            assertFalse(overlay.markers.any{it.isCurrent})
            assertTrue(overlay.arcs.isEmpty())
        }
        val empty=HomeGlobeTextureOverlay.build(HomeGlobeGeometry.build(null,listOf("ZZ"),includeLegacySurface=false))
        assertTrue(empty.markers.isEmpty());assertTrue(empty.arcs.isEmpty())
    }
}
