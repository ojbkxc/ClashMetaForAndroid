package com.github.kr328.clash
import com.github.kr328.clash.design.model.HomeGlobeSphere
import com.github.kr328.clash.design.model.HomeGlobeTextureRenderer
import com.github.kr328.clash.design.model.HomeGlobeTextureRenderer.Grade
import com.github.kr328.clash.design.model.HomeGlobeTextureRenderer.Texture
import java.io.File
import javax.imageio.ImageIO
import kotlin.math.PI
import org.junit.Assert.*
import org.junit.Test
class HomeGlobeTextureRendererTest {
    private val renderer=HomeGlobeTextureRenderer
    private val tex by lazy {
        val root=generateSequence(File(System.getProperty("user.dir")).canonicalFile){it.parentFile}
            .first{it.resolve("design/src/main/res/drawable-nodpi/home_globe_earth_texture.jpg").isFile}
        val im=ImageIO.read(root.resolve("design/src/main/res/drawable-nodpi/home_globe_earth_texture.jpg"))
        assertEquals(512,im.width);assertEquals(256,im.height)
        Texture(im.width,im.height,im.getRGB(0,0,im.width,im.height,null,0,im.width))
    }
    @Test fun projectionSamplesRealSaharaAndPacificNotFakeMap(){
        fun sample(lat:Double,lon:Double)=tex.sample(lat*PI/180,lon*PI/180)
        val sand=sample(20.0,15.0)
        val sea=sample(0.0,-145.0)
        assertTrue((sand ushr 16 and 255) > (sea ushr 16 and 255)+80)
        assertTrue((sand ushr 8 and 255) > (sea ushr 8 and 255)+50)
        assertEquals(tex.sample(0.3, -PI),tex.sample(0.3, PI))
    }
    @Test fun gridCellCentersWrapDatelineAndClampPoleAndDefensiveCopy(){
        val pix=IntArray(512*256){0xff000000.toInt()}
        pix[0]=0xffff0000.toInt();pix[511]=0xff0000ff.toInt()
        val t=Texture(512,256,pix)
        assertEquals(0xff0000,t.sample(PI/2,-PI+PI/512))
        assertEquals(0x0000ff,t.sample(PI/2,PI-PI/512))
        assertEquals(0x800080,t.sample(PI/2,-PI))
        assertEquals(t.sample(PI/2,-PI),t.sample(PI/2,PI))
        pix.fill(0)
        assertEquals(0xff0000,t.sample(PI/2,-PI+PI/512))
    }
    @Test fun textureDimensionsAndRasterSizeBounded(){
        try{Texture(513,256,IntArray(1));fail()}catch(_:IllegalArgumentException){}
        try{renderer.render(385,tex,HomeGlobeSphere.Camera(0.0,0.0),true);fail()}catch(_:IllegalArgumentException){}
        for(size in listOf(132,264,384)){
            val a=renderer.render(size,tex,HomeGlobeSphere.Camera(21.0,128.0),true)
            assertEquals(size*size,a.size);assertEquals(0,a.first());assertEquals(0,a.last())
            assertEquals(255,a[size*(size/2)+size/2] ushr 24)
        }
    }
    @Test fun realRegionalCameraChangesAndGradesAreDeterministic(){
        val jp=HomeGlobeSphere.Camera(35.89,138.44)
        val us=HomeGlobeSphere.Camera(39.54,-97.48)
        val a=renderer.render(132,tex,jp,true)
        assertArrayEquals(a,renderer.render(132,tex,jp,true))
        assertFalse(a.contentEquals(renderer.render(132,tex,us,true)))
        assertFalse(a.contentEquals(renderer.render(132,tex,jp,false)))
        assertFalse(a.contentEquals(renderer.render(132,tex,jp,true,Grade.Natural)))
        assertEquals(1.0,jp.project(35.89,138.44)!!.depth,1e-10)
    }
    @Test fun cancelledScanlineAbortsCacheBuildWithoutReturningPixels(){
        var rows=0
        try {
            renderer.render(384,tex,HomeGlobeSphere.Camera(0.0,0.0),true,
                checkCancelled={ if (++rows==3) throw java.util.concurrent.CancellationException() })
            fail("cancelled render returned pixels")
        } catch(_:java.util.concurrent.CancellationException) { assertEquals(3,rows) }
    }
    @Test fun polesAndBothAntimeridianCentersDoNotCreateArtifacts(){
        for(lat in listOf(-90.0,-60.0,0.0,60.0,90.0)){
            val east=renderer.render(132,tex,HomeGlobeSphere.Camera(lat,180.0),true)
            val west=renderer.render(132,tex,HomeGlobeSphere.Camera(lat,-180.0),true)
            assertTrue(east.zip(west).count{it.first!=it.second}<10)
        }
    }
}
