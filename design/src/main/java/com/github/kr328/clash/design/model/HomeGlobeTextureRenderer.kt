package com.github.kr328.clash.design.model

import kotlin.math.PI
import kotlin.math.asin
import kotlin.math.atan2
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.pow
import kotlin.math.sqrt

/**
 * Offline natural Earth alternative for HomeGlobeSphere. Uses NASA Earth
 * Observatory Blue Marble Next Generation, July 2004 (not live weather,
 * not actual node location). See source/credit document. All camera basis,
 * radius and max cache size remain shared with the tested sphere renderer.
 */
object HomeGlobeTextureRenderer {
    enum class Grade { Natural, Cinematic }

    class Texture(val width: Int, val height: Int, data: IntArray) {
        init {
            require(width == 512 || width == 1024)
            require(height == width / 2 && data.size == width * height)
        }
        private val colors = data.copyOf()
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
    private fun softPeak(value:Double):Double =
        if (value<=195.0) value else 195.0+60.0*(1.0-exp(-(value-195.0)/75.0))

    /**
     * One bounded off-main cache rebuild only. Negative alpha or nonfinite
     * latitude cannot enter through the shared validated Camera. UI must
     * reject stale result by its generation and own drawing/animation state.
     * No invented clouds or topology, no new IPC, no network.
     */
    fun render(size: Int, texture: Texture, camera: HomeGlobeSphere.Camera, running: Boolean,
               grade: Grade = Grade.Cinematic, checkCancelled: () -> Unit = {}): IntArray {
        require(size in 1..HomeGlobeSphere.maxSize)
        val out=IntArray(size*size)
        val center=size*.5
        val radius=size*HomeGlobeSphere.diameterFraction*.5
        val movie=grade==Grade.Cinematic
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
                val illum=(if (running && movie) 0.58+0.65*diffuse.pow(.82) else .38+.83*diffuse.pow(.82))*(1-.18*(1-z)*(1-z))
                val limb=(-sx*.42+sy*.72+.19).coerceIn(0.0,1.0)
                val haze=exp(-(((rho-.977)/(if (running && movie) 0.046 else .028)).let{it*it}))*(.16+.84*limb)
                val bright=exp(-((sx+.40)*(sx+.40)/.52+(sy-.44)*(sy-.44)/.22))*z
                var rr:Double; var gg:Double; var bb:Double
                if(!running) {
                    rr=(l*.64+11)*illum + haze*8
                    gg=(l*.68+15)*illum + haze*11
                    bb=(l*.74+21)*illum + haze*18
                } else if(movie) {
                    // Preserve actual land texture while deepening ocean and
                    // cooling shadows. Restrained atmosphere on lit rim.
                    // Preserve relief contrast but compress reflective snow/ice
                    // highlights, avoiding clipped white patches at small size.
                    val highlight=((l-155.0)/100.0).coerceIn(0.0,1.0)
                    val shoulder=1-.18*highlight.pow(1.2)
                    val shadow=1-diffuse
                    rr=(r*.75+l*.21+5)*illum*shoulder+haze*22+bright*2+shadow*5
                    gg=(g*.84+l*.16+13)*illum*shoulder+haze*62+bright*8+shadow*15
                    bb=(b*.98+l*.16+36)*illum*shoulder+haze*104+bright*15+shadow*32
                    rr=softPeak(rr); gg=softPeak(gg); bb=softPeak(bb)
                } else {
                    rr=(r*.92+l*.08+2)*illum+haze*14
                    gg=(g*.92+l*.08+4)*illum+haze*30
                    bb=(b*.92+l*.08+9)*illum+haze*50
                }
                out[pos++]=((alpha*255+.5).toInt() shl 24) or
                    (byte(rr) shl 16) or (byte(gg) shl 8) or byte(bb)
            }
        }
        return out
    }
}
