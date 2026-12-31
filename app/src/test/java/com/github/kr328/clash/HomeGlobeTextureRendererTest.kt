package com.github.kr328.clash
import com.github.kr328.clash.design.model.HomeGlobeGeometry
import com.github.kr328.clash.design.model.HomeGlobeSphere
import com.github.kr328.clash.design.model.HomeGlobeTextureRenderer
import com.github.kr328.clash.design.model.HomeGlobeTextureRenderer.Grade
import com.github.kr328.clash.design.model.HomeGlobeTextureRenderer.Texture
import java.io.File
import java.security.MessageDigest
import org.junit.Assert.*
import org.junit.Test
class HomeGlobeTextureRendererTest {
    private val renderer=HomeGlobeTextureRenderer
    private val tex by lazy {
        val asset = "design/src/main/res/drawable-nodpi/home_globe_earth_texture.jpg"
        val file = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .map { it.resolve(asset) }.first { it.isFile }
        val digest = MessageDigest.getInstance("SHA-256").digest(file.readBytes())
            .joinToString("") { "%02x".format(it.toInt() and 255) }
        assertEquals("5703db162a3da480e75d184bd28dbb2c6d46dd4bb0893f40e4e85cfc881f18c2", digest)

        // This is an app local JVM unit test, not device instrumentation.
        // AGP compiles its sources against Android's boot classpath, which
        // lacks java.desktop, even though the test runs on the host JDK.
        // Keep desktop symbols out of compiled signatures; decode the real
        // pinned resource with the host's JPEG reader at execution time.
        // Missing decoder or unreadable content fails the test, not a skip.
        val imageIo = Class.forName("javax.imageio.ImageIO")
        val bufferedImage = Class.forName("java.awt.image.BufferedImage")
        val image = requireNotNull(imageIo.getMethod("read", File::class.java).invoke(null, file))
        require(bufferedImage.isInstance(image))
        val width = bufferedImage.getMethod("getWidth").invoke(image) as Int
        val height = bufferedImage.getMethod("getHeight").invoke(image) as Int
        assertEquals(512, width)
        assertEquals(256, height)
        val intType = Int::class.javaPrimitiveType!!
        val pixels = bufferedImage.getMethod(
            "getRGB", intType, intType, intType, intType, IntArray::class.java, intType, intType
        ).invoke(image, 0, 0, width, height, null, 0, width) as IntArray
        Texture(width, height, pixels)
    }

    // Rendering one pixel puts the sampled camera center exactly at
    // x=y=0,z=1. Natural grade gives the same deterministic color response
    // for every camera; compare to a constant texture of the expected RGB.
    // Exercise the public render path rather than reaching into an internal
    // sampler from another Gradle module; do not widen production visibility.
    private fun center(texture: Texture, latitude: Double, longitude: Double): Int =
        renderer.render(1, texture, HomeGlobeSphere.Camera(latitude, longitude), true, Grade.Natural).single()

    private fun reference(rgb: Int): Int =
        center(Texture(512, 256, IntArray(512 * 256) { rgb or 0xff000000.toInt() }), 0.0, 0.0)

    @Test fun projectionSamplesRealSaharaAndPacificNotFakeMap() {
        val sand = center(tex, 20.0, 15.0)
        val sea = center(tex, 0.0, -145.0)
        assertTrue((sand ushr 16 and 255) > (sea ushr 16 and 255) + 80)
        assertTrue((sand ushr 8 and 255) > (sea ushr 8 and 255) + 50)
        val seamLatitude = Math.toDegrees(0.3)
        assertEquals(center(tex, seamLatitude, -180.0), center(tex, seamLatitude, 180.0))
    }

    @Test fun lightGraySurfaceMatchesWebAcrossCoastsShadowsAndIce() {
        val camera = HomeGlobeSphere.Camera(21.0, 128.0)
        fun surface(rgb: Int, running: Boolean = true): IntArray {
            val texture = Texture(512, 256, IntArray(512 * 256) { rgb })
            return renderer.render(132, texture, camera, running)
        }
        val center = 66 * 132 + 68
        val shadow = 100 * 132 + 110
        val ocean = surface(0x0a245f)
        // Similar source luminance, but the coast must still be legible.
        assertEquals(0xffb6bfc5.toInt(), ocean[center])
        assertEquals(0xff848d93.toInt(), ocean[shadow])
        assertEquals(0xffd4d6d8.toInt(), surface(0x18260c)[center])
        assertEquals(0xffedf3f7.toInt(), surface(0xffffff)[center])
        assertEquals(0xffd4d4d4.toInt(), surface(0x0a245f, running = false)[center])
    }

    @Test fun actualJapanViewKeepsLightLowSaturationSurfaceAndNeutralIdleState() {
        val region = requireNotNull(HomeGlobeGeometry.coordinate("JP"))
        val jp = HomeGlobeSphere.Camera(region.latitude.toDouble(), region.longitude.toDouble())
        for (running in listOf(true, false)) {
            val pixels = renderer.render(132, tex, jp, running).filter { it ushr 24 == 255 }
            val values = pixels.map { it ushr 8 and 255 }
            assertTrue(values.average() in 170.0..225.0)
            assertTrue(values.max() - values.min() > 70)
            val maxTint = if (running) 15 else 0
            assertTrue(pixels.all {
                val r = it ushr 16 and 255
                val g = it ushr 8 and 255
                val b = it and 255
                r <= g && g <= b && b - r <= maxTint && b < 255
            })
        }
    }

    @Test fun gridCellCentersWrapDatelineAndClampPoleAndDefensiveCopy() {
        val pixels = IntArray(512 * 256) { 0xff000000.toInt() }
        pixels[0] = 0xffff0000.toInt()
        pixels[511] = 0xff0000ff.toInt()
        val texture = Texture(512, 256, pixels)
        val firstCenter = -180.0 + 180.0 / 512
        val lastCenter = 180.0 - 180.0 / 512
        val red = reference(0xff0000)
        val blue = reference(0x0000ff)
        val blend = reference(0x800080)
        assertNotEquals(red, blue)
        assertNotEquals(red, blend)
        assertNotEquals(blue, blend)
        assertEquals(red, center(texture, 90.0, firstCenter))
        assertEquals(blue, center(texture, 90.0, lastCenter))
        assertEquals(blend, center(texture, 90.0, -180.0))
        assertEquals(center(texture, 90.0, -180.0), center(texture, 90.0, 180.0))
        pixels.fill(0)
        assertEquals(red, center(texture, 90.0, firstCenter))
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
    @Test fun spinSurfaceMatchesFullRenderAcrossLongitudesAndDateline(){
        val out=IntArray(132*132)
        for(running in listOf(true,false)){
            for(lat in listOf(21.0,35.89,-33.87)){
                val surface=renderer.buildSpinSurface(132,tex,lat,running)
                for(lon in listOf(-180.0,-97.48,0.0,128.0,138.44,180.0)){
                    out.fill(0)
                    surface.renderFrame(lon,out)
                    val ref=renderer.render(132,tex,HomeGlobeSphere.Camera(lat,lon),running)
                    var maxDiff=0
                    for(i in ref.indices){
                        val a=ref[i]; val b=out[i]
                        assertEquals("alpha mismatch running=$running lat=$lat lon=$lon i=$i",a ushr 24,b ushr 24)
                        val dr=kotlin.math.abs((a ushr 16 and 255)-(b ushr 16 and 255))
                        val dg=kotlin.math.abs((a ushr 8 and 255)-(b ushr 8 and 255))
                        val db=kotlin.math.abs((a and 255)-(b and 255))
                        maxDiff=maxOf(maxDiff,dr,dg,db)
                    }
                    assertTrue("maxDiff=$maxDiff running=$running lat=$lat lon=$lon",maxDiff<=2)
                }
            }
        }
    }
}
