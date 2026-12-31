package com.github.kr328.clash.design.view

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.RectF
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.AttributeSet
import android.view.View
import android.view.ViewTreeObserver
import androidx.appcompat.widget.AppCompatImageButton
import androidx.core.content.ContextCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.HomeGlobeGeometry
import com.github.kr328.clash.design.model.HomeGlobeRasterGate
import com.github.kr328.clash.design.model.HomeGlobeSphere
import com.github.kr328.clash.design.model.HomeGlobeTextureRenderer
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.sin

/** The original single power button, with a cached offline textured Earth.
 * All lines are schematic region links; positive aggregate byte movement is
 * only an activity cue, never a claim of traffic to individual countries. */
class HomeGlobeButton @JvmOverloads constructor(
    context: Context, attrs: AttributeSet? = null, defStyleAttr: Int = androidx.appcompat.R.attr.imageButtonStyle,
) : AppCompatImageButton(context, attrs, defStyleAttr) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    // The globe surface stays light in both themes. The focus ring sits on the page.
    private val currentColor = ContextCompat.getColor(context, R.color.color_light_status_success)
    private val focusColor = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val visibleRect = Rect()
    private val dial = RectF()
    private val arcPath = Path()
    private val powerManager = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
    private var globe = false
    private var active = false
    private var regions = emptyList<String>()
    private var current: String? = null
    private var scene: HomeGlobeGeometry.Scene? = null

    private data class GlobeMarker(val vx: Double, val vy: Double, val vz: Double, val isCurrent: Boolean)
    private var markers = emptyList<GlobeMarker>()
    private var projX = FloatArray(HomeGlobeGeometry.MAX_MARKERS)
    private var projY = FloatArray(HomeGlobeGeometry.MAX_MARKERS)
    private var projDepth = FloatArray(HomeGlobeGeometry.MAX_MARKERS)
    private var projFade = FloatArray(HomeGlobeGeometry.MAX_MARKERS)
    private val arcTargets = IntArray(MAX_DRAW_ARCS)
    private val arcDist2 = FloatArray(MAX_DRAW_ARCS)

    // One surface rebuild only for camera/size/actual running state changes.
    // Camera/size keys do not change on traffic samples or equal catalogue reads.
    private val rasterGate = HomeGlobeRasterGate()
    private val rasterLock = Mutex()
    private var renderScope: CoroutineScope? = null
    private var renderJob: Job? = null
    private var texture: HomeGlobeTextureRenderer.Texture? = null
    private var spinSurface: HomeGlobeTextureRenderer.SpinSurface? = null
    private var framePixels: IntArray? = null
    private var frameBitmap: Bitmap? = null
    private var renderedKey: HomeGlobeRasterGate.Key? = null
    private var renderedLat = 0.0
    private var renderedLon = 0.0
    private var lastCurrentForSpin: String? = null
    private data class BuiltSurface(
        val texture: HomeGlobeTextureRenderer.Texture,
        val surface: HomeGlobeTextureRenderer.SpinSurface,
        val pixels: IntArray,
        val bitmap: Bitmap,
    )

    private var scrollObserver: ViewTreeObserver? = null
    private val scrollListener = ViewTreeObserver.OnScrollChangedListener {
        if (globe) onGlobalVisibilityChanged()
    }

    private var trafficUntil = 0L
    private var trafficGlow = 0f
    private var transitionUntil = 0L
    private var spinLonOffsetDeg = 0.0
    private var arcPhase = 0f
    private var pulsePhase = 0f
    private var framePosted = false
    private var lastMotionAllowed = false
    private var lastMotionCheck = 0L
    private var lastFrameNanos = 0L

    private val frame = Runnable {
        framePosted = false
        val nowMs = SystemClock.elapsedRealtime()
        val nowNanos = SystemClock.elapsedRealtimeNanos()
        if (nowMs - lastMotionCheck >= MOTION_POLICY_INTERVAL_MS) refreshMotionPolicy(nowMs)
        if (!canDrawAnimation()) {
            stopAnimation()
            invalidate()
            return@Runnable
        }
        val dtSec = if (lastFrameNanos == 0L) 0f
        else ((nowNanos - lastFrameNanos) / 1_000_000_000.0).toFloat().coerceIn(0f, MAX_DT_SEC)
        lastFrameNanos = nowNanos

        if (dtSec > 0f) {
            spinLonOffsetDeg = (spinLonOffsetDeg + SPIN_DEG_PER_SEC * dtSec) % 360.0
            val targetGlow = if (nowMs < trafficUntil) 1f else 0f
            val rate = if (targetGlow > trafficGlow) 3.5f else 1.8f
            trafficGlow = if (targetGlow > trafficGlow) {
                (trafficGlow + rate * dtSec).coerceAtMost(targetGlow)
            } else {
                (trafficGlow - rate * dtSec).coerceAtLeast(targetGlow)
            }
            arcPhase = (arcPhase + dtSec * 0.55f) % 1f
            pulsePhase = (pulsePhase + dtSec * (0.75f + 0.55f * trafficGlow)) % 1f
        }
        if (nowMs >= trafficUntil) trafficUntil = 0L

        val surface = spinSurface
        val pixels = framePixels
        val bitmap = frameBitmap
        if (surface != null && pixels != null && bitmap != null && renderedKey == rasterGate.desired) {
            val liveLon = wrapLongitude(renderedLon + spinLonOffsetDeg)
            surface.renderFrame(liveLon, pixels)
            bitmap.setPixels(pixels, 0, surface.size, 0, 0, surface.size, surface.size)
        }
        invalidate()
        scheduleFrame()
    }

    /** Idempotent: 1s traffic and 5s route refreshes do not rebuild geometry. */
    fun setGlobe(enabled: Boolean, running: Boolean, regionIds: List<String>, currentRegion: String?) {
        val selected = currentRegion.takeIf { running && enabled }
        val nextRegions = regionIds.distinct().sorted()
        val nextActive = running && enabled
        if (globe == enabled && active == nextActive && regions == nextRegions && current == selected) return
        val currentChanged = current != selected
        globe = enabled
        active = nextActive
        regions = nextRegions
        current = selected
        if (!active) {
            stopAnimation()
            spinLonOffsetDeg = 0.0
            trafficGlow = 0f
        }
        scene = if (globe) HomeGlobeGeometry.build(current, regions, includeLegacySurface = false) else null
        markers = if (globe) buildMarkers(current, nextRegions) else emptyList()
        if (markers.size > projX.size) {
            projX = FloatArray(markers.size)
            projY = FloatArray(markers.size)
            projDepth = FloatArray(markers.size)
            projFade = FloatArray(markers.size)
        }
        if (currentChanged) {
            spinLonOffsetDeg = 0.0
        }
        if (!globe) {
            texture = null
            spinSurface = null
            framePixels = null
            frameBitmap = null
            renderedKey = null
        }
        updateRasterKey()
        invalidate()
    }

    private fun buildMarkers(currentRegion: String?, regionIds: List<String>): List<GlobeMarker> {
        val out = ArrayList<GlobeMarker>(HomeGlobeGeometry.MAX_MARKERS)
        val seen = HashSet<String>(HomeGlobeGeometry.MAX_MARKERS)
        fun add(code: String, isCurrent: Boolean) {
            if (out.size >= HomeGlobeGeometry.MAX_MARKERS || !seen.add(code)) return
            val coord = HomeGlobeGeometry.coordinate(code) ?: return
            val latRad = coord.latitude * DEG_TO_RAD
            val lonRad = coord.longitude * DEG_TO_RAD
            val cosLat = cos(latRad)
            out.add(GlobeMarker(cosLat * cos(lonRad), cosLat * sin(lonRad), sin(latRad), isCurrent))
        }
        if (currentRegion != null) add(currentRegion, true)
        for (id in regionIds) {
            if (out.size >= HomeGlobeGeometry.MAX_MARKERS) break
            if (id != currentRegion) add(id, false)
        }
        return out
    }

    private fun rasterVisible(): Boolean = globe && isAttachedToWindow && isShown &&
        windowVisibility == View.VISIBLE && hasWindowFocus() && getGlobalVisibleRect(visibleRect)

    private fun updateRasterKey() {
        val center = scene?.center
        val size = min(min(width, height), SPIN_MAX_SIZE)
        val key = if (globe && center != null && size > 0) {
            HomeGlobeRasterGate.Key(size, center.latitude.toDouble(), center.longitude.toDouble(), active)
        } else null
        if (rasterGate.update(key)) {
            renderJob?.cancel()
            renderJob = null
            if (!globe || size <= 0) {
                spinSurface = null
                framePixels = null
                frameBitmap = null
                renderedKey = null
                stopAnimation()
            }
        }
        ensureRaster()
    }

    private fun decodeTexture(): HomeGlobeTextureRenderer.Texture {
        val options = BitmapFactory.Options().apply {
            inScaled = false
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        val source = requireNotNull(BitmapFactory.decodeResource(resources, R.drawable.home_globe_earth_texture, options))
        try {
            require(source.width == 512 && source.height == 256)
            val pixels = IntArray(source.width * source.height)
            source.getPixels(pixels, 0, source.width, 0, 0, source.width, source.height)
            return HomeGlobeTextureRenderer.Texture(source.width, source.height, pixels)
        } finally { source.recycle() }
    }

    private fun ensureRaster() {
        val scope = renderScope ?: return
        val ticket = rasterGate.begin(rasterVisible()) ?: return
        val previousTexture = texture
        val hadBitmap = frameBitmap != null
        renderJob = scope.launch {
            val result = try {
                withContext(Dispatchers.Default) {
                    rasterLock.withLock {
                        ensureActive()
                        val source = previousTexture ?: decodeTexture()
                        ensureActive()
                        val key = ticket.key
                        val surface = HomeGlobeTextureRenderer.buildSpinSurface(
                            size = key.size,
                            texture = source,
                            latitude = key.latitude,
                            running = key.running,
                            checkCancelled = { ensureActive() },
                        )
                        ensureActive()
                        val pixels = IntArray(key.size * key.size)
                        surface.renderFrame(key.longitude, pixels)
                        ensureActive()
                        val bitmap = Bitmap.createBitmap(key.size, key.size, Bitmap.Config.ARGB_8888)
                        bitmap.setPixels(pixels, 0, key.size, 0, 0, key.size, key.size)
                        BuiltSurface(source, surface, pixels, bitmap)
                    }
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { null } // neutral fallback, no misleading old texture or retry loop
            if (!rasterGate.finish(ticket, rasterVisible())) return@launch
            if (result != null) {
                val regionSwitched = lastCurrentForSpin != current
                lastCurrentForSpin = current
                if (regionSwitched) spinLonOffsetDeg = 0.0
                texture = result.texture
                spinSurface = result.surface
                framePixels = result.pixels
                frameBitmap = result.bitmap
                renderedKey = ticket.key
                renderedLat = ticket.key.latitude
                renderedLon = ticket.key.longitude
                val nowMs = SystemClock.elapsedRealtime()
                refreshMotionPolicy(nowMs)
                if (!hadBitmap) transitionUntil = nowMs + 160L
                startAnimationIfReady(nowMs)
            }
            invalidate()
        }
    }

    private fun cancelRasterPending() {
        rasterGate.cancelPending()
        renderJob?.cancel()
        renderJob = null
    }

    private fun onGlobalVisibilityChanged() {
        if (!rasterVisible()) {
            cancelRasterPending()
            stopAnimation()
            trafficUntil = 0L
        } else {
            ensureRaster()
            val nowMs = SystemClock.elapsedRealtime()
            refreshMotionPolicy(nowMs)
            startAnimationIfReady(nowMs)
        }
    }

    fun acceptsTrafficSamples(): Boolean {
        refreshMotionPolicy(SystemClock.elapsedRealtime())
        return current != null && scene?.centerRegion != null && canDrawAnimation()
    }

    fun observeTraffic(moving: Boolean) {
        val nowMs = SystemClock.elapsedRealtime()
        refreshMotionPolicy(nowMs)
        if (!active || !canDrawAnimation()) {
            trafficUntil = 0L
            trafficGlow = 0f
            return
        }
        if (moving && current != null && scene?.centerRegion != null) {
            trafficUntil = nowMs + TRAFFIC_WINDOW_MS
            startAnimationIfReady(nowMs)
        }
    }

    fun clearTraffic() {
        val wasActive = trafficUntil != 0L || trafficGlow > 0f || framePosted
        trafficUntil = 0L
        trafficGlow = 0f
        if (!canDrawAnimation()) stopAnimation()
        if (wasActive) invalidate()
    }

    private fun refreshMotionPolicy(nowMs: Long) {
        if (nowMs - lastMotionCheck < MOTION_POLICY_INTERVAL_MS && lastMotionCheck != 0L) return
        lastMotionCheck = nowMs
        lastMotionAllowed = systemMotionAllowed()
    }

    private fun systemMotionAllowed(): Boolean {
        if (powerManager?.isPowerSaveMode == true) return false
        return if (Build.VERSION.SDK_INT >= 26) ValueAnimator.areAnimatorsEnabled() else runCatching {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
        }.getOrDefault(false)
    }

    private fun canDrawAnimation(): Boolean = active && lastMotionAllowed && rasterVisible() &&
        frameBitmap != null && spinSurface != null && renderedKey == rasterGate.desired

    private fun startAnimationIfReady(nowMs: Long) {
        if (canDrawAnimation()) {
            if (!framePosted) {
                lastFrameNanos = SystemClock.elapsedRealtimeNanos()
                scheduleFrame()
            }
        } else {
            if (nowMs >= transitionUntil) transitionUntil = 0L
            stopAnimation()
        }
    }

    private fun scheduleFrame() {
        if (!framePosted && canDrawAnimation()) {
            framePosted = true
            postOnAnimation(frame)
        }
    }

    private fun stopAnimation() {
        removeCallbacks(frame)
        framePosted = false
        lastFrameNanos = 0L
        transitionUntil = 0L
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        renderScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
        scrollObserver = viewTreeObserver.also { it.addOnScrollChangedListener(scrollListener) }
        updateRasterKey()
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (globe) onGlobalVisibilityChanged()
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        if (globe) onGlobalVisibilityChanged()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (globe) onGlobalVisibilityChanged()
    }

    override fun onDetachedFromWindow() {
        scrollObserver?.takeIf { it.isAlive }?.removeOnScrollChangedListener(scrollListener)
        scrollObserver = null
        stopAnimation()
        trafficUntil = 0L
        trafficGlow = 0f
        cancelRasterPending()
        rasterGate.update(null)
        renderScope?.cancel()
        renderScope = null
        spinSurface = null
        framePixels = null
        frameBitmap = null
        renderedKey = null
        texture = null
        super.onDetachedFromWindow()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (globe) updateRasterKey()
    }

    private fun wrapLongitude(lon: Double): Double {
        var wrapped = (lon + 180.0) % 360.0
        if (wrapped < 0.0) wrapped += 360.0
        return wrapped - 180.0
    }

    private fun drawRotatingOverlay(canvas: Canvas, camLatDeg: Double, camLonDeg: Double) {
        val list = markers
        if (list.isEmpty()) return
        val latRad = camLatDeg * DEG_TO_RAD
        val lonRad = camLonDeg * DEG_TO_RAD
        val cosA = cos(latRad)
        val sinA = sin(latRad)
        val cosB = cos(lonRad)
        val sinB = sin(lonRad)
        val nx = cosA * cosB
        val ny = cosA * sinB
        val nz = sinA
        val ex = -sinB
        val ey = cosB
        val ux = -sinA * cosB
        val uy = -sinA * sinB
        val uz = cosA

        var currentIndex = -1
        for (i in list.indices) {
            val m = list[i]
            val depth = m.vx * nx + m.vy * ny + m.vz * nz
            projDepth[i] = depth.toFloat()
            projX[i] = (m.vx * ex + m.vy * ey).toFloat()
            projY[i] = (-(m.vx * ux + m.vy * uy + m.vz * uz)).toFloat()
            val t = ((depth - 0.02) / 0.22).coerceIn(0.0, 1.0).toFloat()
            projFade[i] = t * t * (3f - 2f * t)
            if (m.isCurrent) currentIndex = i
        }

        if (active && currentIndex >= 0 && projFade[currentIndex] > 0.01f) {
            val cx0 = projX[currentIndex]
            val cy0 = projY[currentIndex]
            val curFade = projFade[currentIndex]
            var arcCount = 0
            for (i in list.indices) {
                if (i == currentIndex || projDepth[i] <= 0.14f) continue
                val dx = projX[i] - cx0
                val dy = projY[i] - cy0
                val d2 = dx * dx + dy * dy
                if (d2 < 0.02f) continue
                if (arcCount < MAX_DRAW_ARCS) {
                    arcTargets[arcCount] = i
                    arcDist2[arcCount] = d2
                    arcCount++
                } else {
                    var minIdx = 0
                    for (j in 1 until MAX_DRAW_ARCS) {
                        if (arcDist2[j] < arcDist2[minIdx]) minIdx = j
                    }
                    if (d2 > arcDist2[minIdx]) {
                        arcTargets[minIdx] = i
                        arcDist2[minIdx] = d2
                    }
                }
            }

            paint.style = Paint.Style.STROKE
            paint.strokeCap = Paint.Cap.ROUND
            paint.strokeWidth = 0.010f
            val baseArcAlpha = (0.24f + 0.34f * trafficGlow) * 255f
            for (a in 0 until arcCount) {
                val ti = arcTargets[a]
                val fade = min(curFade, projFade[ti])
                if (fade <= 0.01f) continue
                val tx = projX[ti]
                val ty = projY[ti]
                val mx = (cx0 + tx) * 0.5f
                val my = (cy0 + ty) * 0.5f
                val dx = tx - cx0
                val dy = ty - cy0
                val bend = if (a % 2 == 0) 0.22f else -0.22f
                val qx = mx - dy * bend
                val qy = my + dx * bend
                arcPath.rewind()
                arcPath.moveTo(cx0, cy0)
                arcPath.quadTo(qx, qy, tx, ty)
                paint.color = 0x00284248 or ((baseArcAlpha * fade).toInt().coerceIn(0, 255) shl 24)
                canvas.drawPath(arcPath, paint)
            }

            if (trafficGlow > 0.02f) {
                paint.style = Paint.Style.FILL
                val rgb = currentColor and 0x00ffffff
                for (a in 0 until arcCount) {
                    val ti = arcTargets[a]
                    val fade = min(curFade, projFade[ti]) * trafficGlow
                    if (fade <= 0.02f) continue
                    val tx = projX[ti]
                    val ty = projY[ti]
                    val mx = (cx0 + tx) * 0.5f
                    val my = (cy0 + ty) * 0.5f
                    val dx = tx - cx0
                    val dy = ty - cy0
                    val bend = if (a % 2 == 0) 0.22f else -0.22f
                    val qx = mx - dy * bend
                    val qy = my + dx * bend
                    val t = (arcPhase + a * 0.17f) % 1f
                    val u = 1f - t
                    val px = u * u * cx0 + 2f * u * t * qx + t * t * tx
                    val py = u * u * cy0 + 2f * u * t * qy + t * t * ty
                    val edgeFade = sin(t * PI).toFloat()
                    val alpha = (210f * fade * edgeFade).toInt().coerceIn(0, 255)
                    if (alpha > 0) {
                        paint.color = rgb or (alpha shl 24)
                        canvas.drawCircle(px, py, 0.017f, paint)
                    }
                }
            }
        }

        // Draw non-current front-hemisphere markers first, then active marker on top.
        paint.style = Paint.Style.FILL
        for (i in list.indices) {
            if (list[i].isCurrent && active) continue
            val fade = projFade[i]
            if (fade <= 0.01f) continue
            val baseAlpha = if (active) 0xb3 else 0x80
            val rgb = if (active) 0x00273a40 else 0x00404549
            val alpha = (baseAlpha * fade).toInt().coerceIn(0, 255)
            paint.color = rgb or (alpha shl 24)
            canvas.drawCircle(projX[i], projY[i], 0.021f, paint)
        }

        if (active && currentIndex >= 0 && projFade[currentIndex] > 0.01f) {
            val fade = projFade[currentIndex]
            val cx = projX[currentIndex]
            val cy = projY[currentIndex]
            val pulseAlpha = ((80f + 95f * trafficGlow) * (1f - pulsePhase) * fade).toInt().coerceIn(0, 255)
            if (pulseAlpha > 0) {
                paint.style = Paint.Style.STROKE
                paint.strokeWidth = 0.010f
                paint.color = (currentColor and 0x00ffffff) or (pulseAlpha shl 24)
                canvas.drawCircle(cx, cy, 0.068f + pulsePhase * (0.055f + 0.022f * trafficGlow), paint)
                paint.style = Paint.Style.FILL
            }
            paint.color = 0x00243439 or ((0x30 * fade).toInt().coerceIn(0, 255) shl 24)
            canvas.drawCircle(cx, cy, 0.090f, paint)
            paint.color = 0x00ffffff or ((0xff * fade).toInt().coerceIn(0, 255) shl 24)
            canvas.drawCircle(cx, cy, 0.056f, paint)
            paint.color = (currentColor and 0x00ffffff) or ((0xff * fade).toInt().coerceIn(0, 255) shl 24)
            canvas.drawCircle(cx, cy, 0.037f, paint)
        }
    }

    override fun onDraw(canvas: Canvas) {
        if (!globe) { super.onDraw(canvas); return }
        val size = min(width, height)
        if (size <= 0) return
        val radius = (size * HomeGlobeSphere.diameterFraction * 0.5).toFloat()
        val left = (width - size) * 0.5f
        val top = (height - size) * 0.5f
        dial.set(left, top, left + size, top + size)
        val bitmap = frameBitmap
        val nowMs = SystemClock.elapsedRealtime()
        if (bitmap == null) {
            paint.style = Paint.Style.FILL
            paint.color = if (active) 0xffb8c1c7.toInt() else 0xffd4d4d4.toInt()
            canvas.drawCircle(width * 0.5f, height * 0.5f, radius, paint)
            ensureRaster()
        } else {
            bitmapPaint.alpha = if (transitionUntil > nowMs) {
                (235 + 20 * (1f - (transitionUntil - nowMs) / 160f)).toInt().coerceIn(235, 255)
            } else 255
            canvas.drawBitmap(bitmap, null, dial, bitmapPaint)
            canvas.save()
            canvas.translate(width * 0.5f, height * 0.5f)
            canvas.scale(radius, radius)
            drawRotatingOverlay(canvas, renderedLat, wrapLongitude(renderedLon + spinLonOffsetDeg))
            canvas.restore()
            if (renderedKey != rasterGate.desired) ensureRaster()
        }
        // The whole globe remains the single ImageButton; no second small
        // power glyph or hit target. Existing click text/TalkBack is unchanged.
        if (isPressed || isFocused) {
            paint.color = focusColor
            paint.alpha = 128
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = 2f * resources.displayMetrics.density
            canvas.drawCircle(width * 0.5f, height * 0.5f, radius + size * 0.006f, paint)
            paint.style = Paint.Style.FILL
        }
    }

    private companion object {
        const val DEG_TO_RAD = PI / 180.0
        const val SPIN_MAX_SIZE = 224
        const val SPIN_DEG_PER_SEC = -6.5
        const val MAX_DT_SEC = 0.05f
        const val TRAFFIC_WINDOW_MS = 2600L
        const val MOTION_POLICY_INTERVAL_MS = 500L
        const val MAX_DRAW_ARCS = 6
    }
}
