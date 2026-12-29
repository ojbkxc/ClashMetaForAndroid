package com.github.kr328.clash.design.model

import java.util.Collections
import java.util.Locale
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Decorative, offline unit-radius globe for the home connection control.
 * No IP, coordinates from a real device, route authorization or network state.
 * Only the supplied known ISO region IDs are represented. All geometry is
 * cached in one scene; the renderer must not write to its primitive arrays.
 */
object HomeGlobeGeometry {
    const val MAX_MARKERS = 36
    const val MAX_ARCS = 8
    const val MAX_PARTICLES = 24
    const val MAX_REGIONS = 249
    const val MIN_MARKER_SEPARATION = 0.15f
    private const val MAX_FRONT = 24
    private const val MAX_REAR = MAX_MARKERS - MAX_FRONT
    private const val FRONT_RADIUS = 0.76f
    private const val REAR_RADIUS = 0.93f
    private const val ARC_STEPS = 12
    private const val PARTICLES_PER_ARC = 3
    private const val DEG = PI / 180.0

    data class Coordinate(val latitude: Float, val longitude: Float)
    data class Marker(
        val x: Float,
        val y: Float,
        /** Deterministic member ISO IDs; a cluster is a visual aggregate. */
        val regionIds: List<String>,
        val isCurrent: Boolean,
        /** Rear-hemisphere markers are explicit rim indicators, not front
         * geographic coordinates. They must be visually distinguished. */
        val isRear: Boolean,
    ) {
        val count: Int get() = regionIds.size
    }

    class Scene internal constructor(
        val centerRegion: String?,
        val center: Coordinate,
        val regionCount: Int,
        /** [x,y...] canonical unit-circle, Canvas drawPoints. */
        val landPoints: FloatArray,
        /** [x1,y1,x2,y2...] cached graticule, Canvas drawLines. */
        val gridSegments: FloatArray,
        val markers: List<Marker>,
        /** [x1,y1,x2,y2...] stylized curves; does NOT describe measured traffic. */
        val arcSegments: FloatArray,
        private val arcPoints: FloatArray,
        val arcCount: Int,
    ) {
        val particleCount: Int get() = arcCount * PARTICLES_PER_ARC
        val landPointCount: Int get() = landPoints.size / 2
        val markerCount: Int get() = markers.size

        /**
         * Fill the caller's reusable [x,y...] array. No per-frame allocation,
         * no clock access, and no geometry rebuilding. The caller decides
         * whether motion is enabled; a phase is an illustrative animation only.
         * Returns number of particles written, not number of floats.
         */
        fun writeParticlePositions(phase: Float, out: FloatArray): Int {
            require(out.size >= particleCount * 2)
            val normalized = if (phase.isFinite()) phase - floor(phase) else 0f
            var write = 0
            for (path in 0 until arcCount) {
                val base = path * (ARC_STEPS + 1) * 2
                for (particle in 0 until PARTICLES_PER_ARC) {
                    val q = normalized + particle.toFloat() / PARTICLES_PER_ARC
                    val progress = (q - floor(q)) * ARC_STEPS
                    val sample = progress.toInt().coerceIn(0, ARC_STEPS - 1)
                    val t = progress - sample
                    val i = base + sample * 2
                    out[write++] = arcPoints[i] + (arcPoints[i + 2] - arcPoints[i]) * t
                    out[write++] = arcPoints[i + 1] + (arcPoints[i + 3] - arcPoints[i + 1]) * t
                }
            }
            return particleCount
        }
    }

    private data class Vec(val x: Double, val y: Double, val z: Double) {
        fun dot(b: Vec): Double = x * b.x + y * b.y + z * b.z
    }
    private data class Projected(val x: Float, val y: Float, val depth: Double)
    private class Projection(center: Coordinate) {
        private val lat = center.latitude * DEG
        private val lon = center.longitude * DEG
        private val normal = sphere(center)
        private val east = Vec(-sin(lon), cos(lon), 0.0)
        private val north = Vec(-sin(lat) * cos(lon), -sin(lat) * sin(lon), cos(lat))
        fun project(v: Vec): Projected = Projected(v.dot(east).toFloat(), -v.dot(north).toFloat(), v.dot(normal))
    }

    private fun sphere(c: Coordinate): Vec {
        val a = c.latitude * DEG
        val b = c.longitude * DEG
        return Vec(cos(a) * cos(b), cos(a) * sin(b), sin(a))
    }
    private fun sphere(lat: Int, lon: Int): Vec = sphere(Coordinate(lat.toFloat(), lon.toFloat()))

    private val allCodes: List<String> by lazy {
        Collections.unmodifiableList(HomeGlobeAtlas.REGION_CODES.chunked(2))
    }
    private val codeIndex by lazy { allCodes.withIndex().associate { it.value to it.index } }
    private val regionCoordinates: List<Coordinate> by lazy {
        allCodes.indices.map { i ->
            Coordinate(HomeGlobeAtlas.regionLatLon[i * 2] / 100f, HomeGlobeAtlas.regionLatLon[i * 2 + 1] / 100f)
        }
    }
    private val regionSphere: List<Vec> by lazy { regionCoordinates.map(::sphere) }
    private val landSphere: List<Vec> by lazy {
        val data = HomeGlobeAtlas.landLatLon
        (0 until data.size / 2).map { i -> sphere(Coordinate(data[2 * i] / 100f, data[2 * i + 1] / 100f)) }
    }

    /** Exact ISO dataset codes, independent of Android's locale data version. */
    fun regionCodes(): List<String> = allCodes

    private fun normalized(id: String?): String? {
        if (id == null || id.length != 2 || id.any { it !in 'A'..'Z' && it !in 'a'..'z' }) return null
        val code = id.uppercase(Locale.ROOT)
        return code.takeIf { it in codeIndex }
    }

    /** Approximate atlas label point, never device or server location. */
    fun coordinate(regionId: String): Coordinate? = normalized(regionId)?.let { regionCoordinates[codeIndex.getValue(it)] }

    private fun regionVector(code: String): Vec = regionSphere[codeIndex.getValue(code)]

    private fun neutralCenter(ids: List<String>): Coordinate {
        // With no identified current node, choose a neutral overview toward
        // the available region set (not a fabricated "active" marker).
        if (ids.isEmpty()) return Coordinate(20f, 0f)
        var x = 0.0
        var y = 0.0
        var z = 0.0
        for (id in ids) {
            val v = regionVector(id)
            x += v.x; y += v.y; z += v.z
        }
        if (sqrt(x * x + y * y + z * z) < 1e-6) return Coordinate(20f, 0f)
        return Coordinate(
            (atan2(z, hypot(x, y)) / DEG).toFloat(),
            (atan2(y, x) / DEG).toFloat(),
        )
    }

    private class PendingMarker(
        val x: Float,
        val y: Float,
        val current: Boolean,
        val rear: Boolean,
        val ids: MutableList<String>,
    )

    private fun dist2(x1: Float, y1: Float, x2: Float, y2: Float): Float {
        val dx = x1 - x2
        val dy = y1 - y2
        return dx * dx + dy * dy
    }

    private fun placeMarkers(
        ids: List<String>, current: String?, projection: Projection, showAllRegions: Boolean,
    ): List<Marker> {
        val result = ArrayList<PendingMarker>(MAX_MARKERS)
        if (current != null) result.add(PendingMarker(0f, 0f, true, false, arrayListOf(current)))
        var frontCount = result.size
        var rearCount = 0
        val separation2 = MIN_MARKER_SEPARATION * MIN_MARKER_SEPARATION - 1e-6f

        fun free(x: Float, y: Float): Boolean = result.none { dist2(x, y, it.x, it.y) < separation2 }

        for (code in ids) {
            if (code == current) continue
            val p = projection.project(regionVector(code))
            val rear = p.depth < 0.0
            if (rear && !showAllRegions) continue
            val angle = if (abs(p.x) + abs(p.y) < 1e-6f) {
                // Only exact antipodes have no defined bearing. This is a
                // rear indicator; no invented geographic coordinate is used.
                (code[0].code * 31L + code[1].code).rem(360) * DEG
            } else atan2(p.y.toDouble(), p.x.toDouble())
            val x = if (rear) (cos(angle) * REAR_RADIUS).toFloat() else p.x * FRONT_RADIUS
            val y = if (rear) (sin(angle) * REAR_RADIUS).toFloat() else p.y * FRONT_RADIUS
            var chosenX = x
            var chosenY = y
            var found = free(x, y)
            // Close labels (e.g. HK/MO/TW) get a small, deterministic
            // displacement first. If space is insufficient, aggregate; never
            // overlap points or hide approved regions from an all-view.
            if (!found && rear) {
                for (step in 1..4) {
                    for (sign in intArrayOf(1, -1)) {
                        val a = angle + sign * step * 0.17
                        val qx = (cos(a) * REAR_RADIUS).toFloat()
                        val qy = (sin(a) * REAR_RADIUS).toFloat()
                        if (free(qx, qy)) {
                            chosenX = qx; chosenY = qy; found = true
                            break
                        }
                    }
                    if (found) break
                }
            } else if (!found) {
                for (ring in 1..2) {
                    val d = MIN_MARKER_SEPARATION * ring
                    for (step in 0 until 12) {
                        val a = angle + step * PI / 6
                        val qx = x + (cos(a) * d).toFloat()
                        val qy = y + (sin(a) * d).toFloat()
                        if (qx * qx + qy * qy <= FRONT_RADIUS * FRONT_RADIUS && free(qx, qy)) {
                            chosenX = qx; chosenY = qy; found = true
                            break
                        }
                    }
                    if (found) break
                }
            }
            val hasRoom = if (rear) rearCount < MAX_REAR else frontCount < MAX_FRONT
            if (found && hasRoom) {
                result.add(PendingMarker(chosenX, chosenY, false, rear, arrayListOf(code)))
                if (rear) rearCount++ else frontCount++
            } else {
                // Prefer a non-current same-hemisphere aggregate, preserve
                // the exact center as a separately legible active marker.
                val existing = result.filter { it.rear == rear && !it.current }
                    .minByOrNull { dist2(it.x, it.y, x, y) }
                // Front marker can be created near the center whenever it
                // is the first neighbor. This fallback also conservatively
                // preserves all IDs for unusual degenerate inputs.
                (existing ?: result.firstOrNull { it.rear == rear })?.ids?.add(code)
            }
        }
        return Collections.unmodifiableList(result.map {
            Marker(it.x, it.y, Collections.unmodifiableList(ArrayList(it.ids)), it.current, it.rear)
        })
    }

    private fun land(projection: Projection): FloatArray {
        val points = FloatArray(landSphere.size * 2)
        var i = 0
        for (v in landSphere) {
            val p = projection.project(v)
            if (p.depth >= 0.025) {
                points[i++] = p.x * 0.96f
                points[i++] = p.y * 0.96f
            }
        }
        return points.copyOf(i)
    }

    private fun grid(projection: Projection): FloatArray {
        val values = ArrayList<Float>(1600)
        fun segment(a: Projected, b: Projected) {
            if (a.depth > 0.025 && b.depth > 0.025) {
                values.add(a.x * 0.96f); values.add(a.y * 0.96f)
                values.add(b.x * 0.96f); values.add(b.y * 0.96f)
            }
        }
        for (lat in -60..60 step 30) {
            var a = projection.project(sphere(lat, -180))
            for (lon in -175..180 step 5) {
                val b = projection.project(sphere(lat, lon))
                segment(a, b); a = b
            }
        }
        for (lon in -180..150 step 30) {
            var a = projection.project(sphere(-90, lon))
            for (lat in -85..90 step 5) {
                val b = projection.project(sphere(lat, lon))
                segment(a, b); a = b
            }
        }
        return values.toFloatArray()
    }

    private data class Arcs(val points: FloatArray, val segments: FloatArray, val count: Int)
    private fun arcs(current: String?, markers: List<Marker>): Arcs {
        if (current == null) return Arcs(FloatArray(0), FloatArray(0), 0)
        val visible = markers.filterNot { it.isCurrent }
            // Prioritize legible relatively distant paths, with deterministic tie-break.
            .sortedWith(compareByDescending<Marker> { it.x * it.x + it.y * it.y }.thenBy { it.regionIds.first() })
            .take(MAX_ARCS)
        val points = FloatArray(visible.size * (ARC_STEPS + 1) * 2)
        val segments = FloatArray(visible.size * ARC_STEPS * 4)
        var write = 0
        var line = 0
        for ((index, m) in visible.withIndex()) {
            val distance = hypot(m.x, m.y)
            val bend = if (index % 2 == 0) 0.23f else -0.23f
            val cx = m.x * 0.5f - m.y * bend
            val cy = m.y * 0.5f + m.x * bend
            for (step in 0..ARC_STEPS) {
                val t = step.toFloat() / ARC_STEPS
                val u = 1f - t
                val x = 2f * u * t * cx + t * t * m.x
                val y = 2f * u * t * cy + t * t * m.y
                if (step > 0) {
                    segments[line++] = points[write - 2]
                    segments[line++] = points[write - 1]
                    segments[line++] = x
                    segments[line++] = y
                }
                points[write++] = x
                points[write++] = y
            }
            check(distance <= 1f + 1e-6f)
        }
        return Arcs(points, segments, visible.size)
    }

    /**
     * Build only when the known region set or selected region changes.
     * showAllRegions=true includes every known requested region via front
     * points or explicit rear rim clusters; false keeps front hemisphere.
     * No current/unknown region input produces no "active" indicator or
     * connection arcs: the overview remains purely decorative.
     */
    fun build(currentRegion: String?, regionIds: Collection<String>, showAllRegions: Boolean = true,
              includeLegacySurface: Boolean = true): Scene {
        val current = normalized(currentRegion)
        // Bounded by the exact ISO code universe rather than allocating a
        // second list for every node/alias supplied by the caller.
        val unique = HashSet<String>(MAX_REGIONS)
        current?.let(unique::add)
        for (id in regionIds) {
            normalized(id)?.let(unique::add)
            if (unique.size == MAX_REGIONS) break
        }
        val ids = unique.sorted()
        val center = current?.let { regionCoordinates[codeIndex.getValue(it)] } ?: neutralCenter(ids)
        val projection = Projection(center)
        val markers = placeMarkers(ids, current, projection, showAllRegions)
        val arcs = if (includeLegacySurface) arcs(current, markers) else Arcs(FloatArray(0), FloatArray(0), 0)
        return Scene(current, center, ids.size,
            if (includeLegacySurface) land(projection) else FloatArray(0),
            if (includeLegacySurface) grid(projection) else FloatArray(0), markers,
            arcs.segments, arcs.points, arcs.count)
    }
}
