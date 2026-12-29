package com.github.kr328.clash.design.model

import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

/** Shared camera basis and bounded cache size for the offline visual globe.
 * No network state, location discovery, geography enforcement or permissions. */
object HomeGlobeSphere {
    const val maxSize = 384
    const val diameterFraction = .926
    private const val rad = PI / 180

    data class Point(val x: Double, val y: Double, val depth: Double)
    class Camera(val latitude: Double, val longitude: Double) {
        init {
            require(latitude.isFinite() && latitude in -90.0..90.0)
            require(longitude.isFinite() && longitude in -180.0..180.0)
        }
        private val a = latitude * rad
        private val b = longitude * rad
        internal val nx = cos(a) * cos(b)
        internal val ny = cos(a) * sin(b)
        internal val nz = sin(a)
        internal val ex = -sin(b)
        internal val ey = cos(b)
        internal val ux = -sin(a) * cos(b)
        internal val uy = -sin(a) * sin(b)
        internal val uz = cos(a)

        /** y positive DOWN, depth <= 0 is not a front hemisphere marker. */
        fun project(lat: Double, lon: Double): Point? {
            if (!lat.isFinite() || lat !in -90.0..90.0 || !lon.isFinite() || lon !in -180.0..180.0)
                return null
            val u = lat * rad
            val v = lon * rad
            val x = cos(u) * cos(v)
            val y = cos(u) * sin(v)
            val z = sin(u)
            return Point(x * ex + y * ey, -(x * ux + y * uy + z * uz), x * nx + y * ny + z * nz)
        }
    }

}
