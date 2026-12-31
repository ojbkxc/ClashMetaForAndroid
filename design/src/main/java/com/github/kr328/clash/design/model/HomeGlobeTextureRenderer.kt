package com.github.kr328.clash.design.model

import kotlin.math.PI
import kotlin.math.asin
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Offline natural Earth alternative for HomeGlobeSphere. Uses NASA Earth
 * Observatory Blue Marble Next Generation, July 2004 (not live weather,
 * not actual node location). See source/credit document. All camera basis,
 * radius and max cache size remain shared with the tested sphere renderer.
 */
object HomeGlobeTextureRenderer {
    enum class Grade { Natural, LightGray }

    class Texture(val width: Int, val height: Int, data: IntArray) {
        init {
            require(width == 512 || width == 1024)
            require(height == width / 2 && data.size == width * height)
        }
        private val colors = data.copyOf()
        internal fun rawColors(): IntArray = colors
        private fun xwrap(i: Int): Int = (i + width) and (width - 1)

        /**
         * BMNG manual: full WGS84 Plate Carree extent, NW -180,+90, SE +180,-90.
         * Texels at grid-cell centers (not edges). Wrap x across antimeridian,
         * clamp y at poles. Packed RGB, no object per raster pixel.
         */
        internal fun sample(latitude: Double, longitude: Double): Int {
            val u = (longitude + PI)/(2*PI)*width-.5
            val v = ((PI/2-latitude)/PI*height-.5).coerceIn(0.0,height-1.0)
            val left = floor(u).toInt()
            val x0 = xwrap(left); val x1 = xwrap(left+1)
            val y0 = v.toInt(); val y1 = (y0+1).coerceAtMost(height-1)
            val fx = u-left
            val fy = v-y0
            val a=colors[y0*width+x0]; val b=colors[y0*width+x1]
            val c=colors[y1*width+x0]; val d=colors[y1*width+x1]
            return (lerpChannel(a,b,c,d,fx,fy,16) shl 16) or
                (lerpChannel(a,b,c,d,fx,fy,8) shl 8) or lerpChannel(a,b,c,d,fx,fy,0)
        }

        private fun lerpChannel(a:Int,b:Int,c:Int,d:Int,fx:Double,fy:Double,shift:Int):Int {
            val l=((a ushr shift and 255)*(1-fx)+(b ushr shift and 255)*fx)
            val r=((c ushr shift and 255)*(1-fx)+(d ushr shift and 255)*fx)
            return (l*(1-fy)+r*fy+.5).toInt().coerceIn(0,255)
        }
    }

    private fun byte(x: Double) = x.toInt().coerceIn(0,255)
    // Preserve texture in bright snow and keep a visible edge on a white page.
    private fun softPeak(value: Double): Double {
        val excess = value - 224.0
        return if (excess <= 0) value else 224.0 + 26.0 * excess / (26.0 + excess)
    }

    /**
     * One bounded off-main cache rebuild only. Negative alpha or nonfinite
     * latitude cannot enter through the shared validated Camera. UI must
     * reject stale result by its generation and own drawing/animation state.
     * No invented clouds or topology, no new IPC, no network.
     */
    fun render(size: Int, texture: Texture, camera: HomeGlobeSphere.Camera, running: Boolean,
               grade: Grade = Grade.LightGray, checkCancelled: () -> Unit = {}): IntArray {
        require(size in 1..HomeGlobeSphere.maxSize)
        val out=IntArray(size*size)
        val center=size*.5
        val radius=size*HomeGlobeSphere.diameterFraction*.5
        val natural = running && grade == Grade.Natural
        val hazeWidth = if (natural) .028 else .046
        var pos=0
        for(iy in 0 until size) {
            checkCancelled() // cooperative cancellation per scanline; not per pixel
            val y=(center-(iy+.5))/radius
            for(ix in 0 until size) {
                val x=((ix+.5)-center)/radius
                val rho=sqrt(x*x+y*y)
                val alpha=((1-rho)*radius+.5).coerceIn(0.0,1.0)
                if(alpha<=0) {pos++;continue}
                val scale=if(rho>1) 1/rho else 1.0
                val sx=x*scale; val sy=y*scale
                val z=sqrt((1-sx*sx-sy*sy).coerceAtLeast(0.0))
                val vx=sx*camera.ex+sy*camera.ux+z*camera.nx
                val vy=sx*camera.ey+sy*camera.uy+z*camera.ny
                val vz=sy*camera.uz+z*camera.nz
                val rgb=texture.sample(asin(vz.coerceIn(-1.0,1.0)),atan2(vy,vx))
                val r=(rgb ushr 16 and 255).toDouble()
                val g=(rgb ushr 8 and 255).toDouble()
                val b=(rgb and 255).toDouble()
                val l=.2126*r+.7152*g+.0722*b
                // Broad key light, with enough ambient light that the
                // terminator does not hide real continents at small scale.
                val diffuse=(-.46*sx+.44*sy+.77*z).coerceIn(0.0,1.0)
                val edge = (1-z)*(1-z)
                val limb=(-sx*.42+sy*.72+.19).coerceIn(0.0,1.0)
                val rim = (rho - .977) / hazeWidth
                val haze = exp(-rim * rim) * (.16 + .84 * limb)
                val rr: Double
                val gg: Double
                val bb: Double
                if (natural) {
                    val illum = (.38 + .83 * diffuse.pow(.82)) * (1 - .18 * edge)
                    rr=(r*.92+l*.08+2)*illum+haze*14
                    gg=(g*.92+l*.08+4)*illum+haze*30
                    bb=(b*.92+l*.08+9)*illum+haze*50
                } else {
                    // In this texture, forests and ocean can have similar luminance.
                    // Use their green/blue difference to keep coastlines in gray.
                    val warmth = ((g - b + 17.0) / 55.0).coerceIn(0.0, 1.0)
                    val relief = .46 * l + 31 * warmth
                    val light = if (running) {
                        135 + 54 * diffuse - 27 * edge + relief
                    } else {
                        172 + 42 * diffuse - 30 * edge + .55 * relief
                    }
                    val gray = softPeak(light + 9 * haze)
                    val cool = if (running) 1 - warmth else 0.0
                    rr = gray - 9 * cool
                    gg = gray
                    bb = gray + 6 * cool
                }
                out[pos++]=((alpha*255+.5).toInt() shl 24) or
                    (byte(rr) shl 16) or (byte(gg) shl 8) or byte(bb)
            }
        }
        return out
    }

    /**
     * Precomputed fixed-latitude LUT for smooth LightGray longitude rotation.
     * Rotating around Earth's polar axis keeps pixel latitude, diffuse, edge,
     * haze and alpha constant, turning every frame into pure bilinear lookup
     * with zero trig/sqrt/exp/pow and zero heap allocations.
     */
    class SpinSurface internal constructor(
        val size: Int,
        val latitude: Double,
        val running: Boolean,
        private val texWidth: Int,
        private val texColors: IntArray,
        private val pixelIndex: IntArray,
        private val row0Offset: IntArray,
        private val row1Offset: IntArray,
        private val fyFixed: ShortArray,
        private val baseUFixed: IntArray,
        private val baseLight: FloatArray,
        private val alphaShifted: IntArray,
    ) {
        private val xMask = texWidth - 1
        private val uSpan = (texWidth shl 8).toDouble()
        private val uMask = (texWidth shl 8) - 1
        private val activeCount = pixelIndex.size

        fun renderFrame(longitudeDeg: Double, out: IntArray) {
            require(out.size == size * size)
            val duFixed = floor(longitudeDeg / 360.0 * uSpan + 0.5).toInt()
            val colors = texColors
            val maskX = xMask
            val maskU = uMask
            val isRunning = running
            for (k in 0 until activeCount) {
                val uFixed = (baseUFixed[k] + duFixed) and maskU
                val x0 = uFixed ushr 8
                val x1 = (x0 + 1) and maskX
                val fx = uFixed and 255
                val invFx = 256 - fx
                val fy = fyFixed[k].toInt()
                val invFy = 256 - fy
                val r0 = row0Offset[k]
                val r1 = row1Offset[k]
                val a = colors[r0 + x0]
                val b = colors[r0 + x1]
                val c = colors[r1 + x0]
                val d = colors[r1 + x1]
                val rTop = (a ushr 16 and 255) * invFx + (b ushr 16 and 255) * fx
                val rBot = (c ushr 16 and 255) * invFx + (d ushr 16 and 255) * fx
                val r = (rTop * invFy + rBot * fy + 32768) ushr 16
                val gTop = (a ushr 8 and 255) * invFx + (b ushr 8 and 255) * fx
                val gBot = (c ushr 8 and 255) * invFx + (d ushr 8 and 255) * fx
                val g = (gTop * invFy + gBot * fy + 32768) ushr 16
                val bTop = (a and 255) * invFx + (b and 255) * fx
                val bBot = (c and 255) * invFx + (d and 255) * fx
                val bl = (bTop * invFy + bBot * fy + 32768) ushr 16
                val l = 0.2126f * r + 0.7152f * g + 0.0722f * bl
                var warmth = (g - bl + 17f) * (1f / 55f)
                if (warmth < 0f) warmth = 0f else if (warmth > 1f) warmth = 1f
                val relief = 0.46f * l + 31f * warmth
                val light = baseLight[k] + if (isRunning) relief else 0.55f * relief
                val excess = light - 224f
                val gray = if (excess <= 0f) light else 224f + 26f * excess / (26f + excess)
                val rr: Int
                val gg: Int
                val bb: Int
                if (isRunning) {
                    val cool = 1f - warmth
                    rr = (gray - 9f * cool).toInt().coerceIn(0, 255)
                    gg = gray.toInt().coerceIn(0, 255)
                    bb = (gray + 6f * cool).toInt().coerceIn(0, 255)
                } else {
                    val gv = gray.toInt().coerceIn(0, 255)
                    rr = gv
                    gg = gv
                    bb = gv
                }
                out[pixelIndex[k]] = alphaShifted[k] or (rr shl 16) or (gg shl 8) or bb
            }
        }
    }

    fun buildSpinSurface(
        size: Int,
        texture: Texture,
        latitude: Double,
        running: Boolean,
        checkCancelled: () -> Unit = {},
    ): SpinSurface {
        require(size in 1..HomeGlobeSphere.maxSize)
        require(latitude.isFinite() && latitude in -90.0..90.0)
        val total = size * size
        val tmpPixel = IntArray(total)
        val tmpRow0 = IntArray(total)
        val tmpRow1 = IntArray(total)
        val tmpFy = ShortArray(total)
        val tmpBaseU = IntArray(total)
        val tmpBaseLight = FloatArray(total)
        val tmpAlpha = IntArray(total)
        val center = size * 0.5
        val radius = size * HomeGlobeSphere.diameterFraction * 0.5
        val latRad = latitude * (PI / 180.0)
        val cosLat = cos(latRad)
        val sinLat = sin(latRad)
        val texW = texture.width
        val texH = texture.height
        val uMask = (texW shl 8) - 1
        val hazeWidth = 0.046
        var pos = 0
        var count = 0
        for (iy in 0 until size) {
            checkCancelled()
            val y = (center - (iy + 0.5)) / radius
            for (ix in 0 until size) {
                val x = ((ix + 0.5) - center) / radius
                val rho = sqrt(x * x + y * y)
                val alpha = ((1 - rho) * radius + 0.5).coerceIn(0.0, 1.0)
                if (alpha <= 0) {
                    pos++
                    continue
                }
                val scale = if (rho > 1) 1 / rho else 1.0
                val sx = x * scale
                val sy = y * scale
                val z = sqrt((1 - sx * sx - sy * sy).coerceAtLeast(0.0))
                val vz = (sy * cosLat + z * sinLat).coerceIn(-1.0, 1.0)
                val t = z * cosLat - sy * sinLat
                val u = (atan2(sx, t) + PI) / (2.0 * PI) * texW - 0.5
                val v = ((PI / 2.0 - asin(vz)) / PI * texH - 0.5).coerceIn(0.0, texH - 1.0)
                val y0 = v.toInt()
                val y1 = (y0 + 1).coerceAtMost(texH - 1)
                val fy = ((v - y0) * 256.0 + 0.5).toInt().coerceIn(0, 256).toShort()
                val baseU = floor(u * 256.0 + 0.5).toInt() and uMask
                val diffuse = (-0.46 * sx + 0.44 * sy + 0.77 * z).coerceIn(0.0, 1.0)
                val edge = (1 - z) * (1 - z)
                val limb = (-sx * 0.42 + sy * 0.72 + 0.19).coerceIn(0.0, 1.0)
                val rim = (rho - 0.977) / hazeWidth
                val haze = exp(-rim * rim) * (0.16 + 0.84 * limb)
                val baseLight = if (running) {
                    135.0 + 54.0 * diffuse - 27.0 * edge + 9.0 * haze
                } else {
                    172.0 + 42.0 * diffuse - 30.0 * edge + 9.0 * haze
                }
                tmpPixel[count] = pos++
                tmpRow0[count] = y0 * texW
                tmpRow1[count] = y1 * texW
                tmpFy[count] = fy
                tmpBaseU[count] = baseU
                tmpBaseLight[count] = baseLight.toFloat()
                tmpAlpha[count] = (alpha * 255.0 + 0.5).toInt() shl 24
                count++
            }
        }
        return SpinSurface(
            size = size,
            latitude = latitude,
            running = running,
            texWidth = texW,
            texColors = texture.rawColors(),
            pixelIndex = tmpPixel.copyOf(count),
            row0Offset = tmpRow0.copyOf(count),
            row1Offset = tmpRow1.copyOf(count),
            fyFixed = tmpFy.copyOf(count),
            baseUFixed = tmpBaseU.copyOf(count),
            baseLight = tmpBaseLight.copyOf(count),
            alphaShifted = tmpAlpha.copyOf(count),
        )
    }
}
