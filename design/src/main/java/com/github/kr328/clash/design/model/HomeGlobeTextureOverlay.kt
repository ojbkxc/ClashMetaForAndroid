package com.github.kr328.clash.design.model

/**
 * The existing catalogue geometry preserves all actual region IDs through
 * front markers and explicit rear rim/cluster indicators; positions are
 * approximate label artwork, not actual network endpoints. The texture
 * shares its exact camera center. At most two front-hemisphere schematic
 * arcs remain, avoiding the dense legacy topology; particles are aggregate
 * activity cues, not packet paths.
 */
object HomeGlobeTextureOverlay {
    const val maxArcs = 2
    data class Arc(val x0: Float, val y0: Float, val cx: Float, val cy: Float,
                   val x1: Float, val y1: Float)

    class Overlay internal constructor(val markers: List<HomeGlobeGeometry.Marker>, val arcs: List<Arc>) {
        val particleCount: Int get() = arcs.size
        fun writeParticles(phase: Float, out: FloatArray): Int {
            require(out.size >= particleCount*2)
            val initial=if(phase.isFinite()) phase-kotlin.math.floor(phase) else 0f
            for (i in arcs.indices) {
                val a=arcs[i]
                val q=initial+i*.23f;val t=q-kotlin.math.floor(q);val u=1-t
                out[i*2]=u*u*a.x0+2*u*t*a.cx+t*t*a.x1
                out[i*2+1]=u*u*a.y0+2*u*t*a.cy+t*t*a.y1
            }
            return particleCount
        }
    }

    fun build(scene: HomeGlobeGeometry.Scene): Overlay {
        val origin = scene.markers.singleOrNull{it.isCurrent}
        val arcs=if(origin==null) emptyList() else scene.markers
            .filter{!it.isCurrent && !it.isRear}
            .sortedWith(compareByDescending<HomeGlobeGeometry.Marker>{
                (it.x-origin.x)*(it.x-origin.x)+(it.y-origin.y)*(it.y-origin.y)
            }.thenBy{it.regionIds.first()})
            .take(maxArcs).mapIndexed { i,m ->
                val bend=if(i%2==0) .16f else -.16f
                val dx=m.x-origin.x;val dy=m.y-origin.y
                Arc(origin.x,origin.y,(origin.x+m.x)*.5f-dy*bend,(origin.y+m.y)*.5f+dx*bend,m.x,m.y)
            }
        return Overlay(scene.markers,arcs)
    }
}
