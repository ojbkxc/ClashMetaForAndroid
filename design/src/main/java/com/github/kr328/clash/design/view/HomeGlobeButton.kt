package com.github.kr328.clash.design.view

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RadialGradient
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.AttributeSet
import android.view.View
import androidx.appcompat.widget.AppCompatImageButton
import com.github.kr328.clash.design.model.HomeGlobeGeometry
import kotlin.math.min

/** The original power button, with a cached stylized map when applicable.
 * All lines are schematic region links; positive aggregate byte movement is
 * only an activity cue, never a claim of traffic to individual countries. */
class HomeGlobeButton @JvmOverloads constructor(
    context: Context, attrs: AttributeSet? = null, defStyleAttr: Int = androidx.appcompat.R.attr.imageButtonStyle,
) : AppCompatImageButton(context, attrs, defStyleAttr) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val visibleRect = Rect()
    private val dial = RectF()
    private val glyph = RectF()
    private val powerManager = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
    private var globe = false
    private var active = false
    private var regions = emptyList<String>()
    private var current: String? = null
    private var scene: HomeGlobeGeometry.Scene? = null
    private var staticBitmap: Bitmap? = null
    private var dirty = true
    private var particles = FloatArray(0)
    private var trafficUntil = 0L
    private var transitionUntil = 0L
    private var framePosted = false
    private var lastMotionAllowed = false
    private var frameTime = 0L
    private val frame = Runnable {
        framePosted = false
        if (!canDrawAnimation()) {
            stopAnimation()
            return@Runnable
        }
        frameTime = SystemClock.elapsedRealtime()
        invalidate()
        scheduleFrame()
    }

    /** Idempotent: 1s traffic and 5s route refreshes do not rebuild geometry. */
    fun setGlobe(enabled: Boolean, running: Boolean, regionIds: List<String>, currentRegion: String?) {
        val selected = currentRegion.takeIf { running && enabled }
        val nextRegions = regionIds.distinct().sorted()
        val nextActive = running && enabled
        if (globe == enabled && active == nextActive && regions == nextRegions && current == selected) return
        val changedRegion = current != selected || regions != nextRegions
        globe = enabled
        active = nextActive
        regions = nextRegions
        current = selected
        stopAnimation()
        scene = if (globe) HomeGlobeGeometry.build(current, regions) else null
        particles = FloatArray((scene?.particleCount ?: 0) * 2)
        dirty = true
        lastMotionAllowed = systemMotionAllowed()
        if (active && changedRegion && canDrawAnimation()) {
            frameTime = SystemClock.elapsedRealtime()
            transitionUntil = frameTime + 160L
            scheduleFrame()
        }
        invalidate()
    }

    fun acceptsTrafficSamples(): Boolean {
        lastMotionAllowed = systemMotionAllowed()
        return current != null && scene != null && canDrawAnimation()
    }

    fun observeTraffic(moving: Boolean) {
        lastMotionAllowed = systemMotionAllowed()
        if (!moving || !active || current == null || scene == null || !canDrawAnimation()) {
            val wasMoving = trafficUntil != 0L
            trafficUntil = 0L
            if (transitionUntil == 0L) stopAnimation()
            if (wasMoving) invalidate()
            return
        }
        frameTime = SystemClock.elapsedRealtime()
        trafficUntil = frameTime + 1000L
        scheduleFrame()
        invalidate()
    }

    fun clearTraffic() {
        val wasAnimated = trafficUntil != 0L || transitionUntil != 0L || framePosted
        stopAnimation()
        if (wasAnimated) invalidate()
    }

    private fun systemMotionAllowed(): Boolean {
        if (powerManager?.isPowerSaveMode == true) return false
        return if (Build.VERSION.SDK_INT >= 26) ValueAnimator.areAnimatorsEnabled() else runCatching {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
        }.getOrDefault(false)
    }

    private fun canDrawAnimation(): Boolean = globe && active && lastMotionAllowed && isAttachedToWindow &&
        isShown && windowVisibility == View.VISIBLE && hasWindowFocus() && getGlobalVisibleRect(visibleRect)

    private fun scheduleFrame() {
        val now = SystemClock.elapsedRealtime()
        if (now >= trafficUntil && now >= transitionUntil) {
            trafficUntil = 0L
            transitionUntil = 0L
            return
        }
        if (!framePosted && canDrawAnimation()) {
            framePosted = true
            postDelayed(frame, 40L) // 25 FPS upper bound, no infinite animator.
        }
    }

    private fun stopAnimation() {
        removeCallbacks(frame)
        framePosted = false
        trafficUntil = 0L
        transitionUntil = 0L
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (!hasWindowFocus) clearTraffic()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (visibility != View.VISIBLE && globe) clearTraffic()
    }

    override fun onDetachedFromWindow() {
        stopAnimation()
        staticBitmap = null
        dirty = true
        super.onDetachedFromWindow()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        dirty = true
        staticBitmap = null
    }

    private fun line(canvas: Canvas, points: FloatArray, color: Int, width: Float) {
        if (points.isEmpty()) return
        paint.color = color
        paint.strokeWidth = width
        paint.strokeCap = Paint.Cap.ROUND
        canvas.drawLines(points, paint)
    }

    private fun drawStatic(canvas: Canvas, size: Float) {
        // Render once per geometry/size change. Cache at max 600x600 pixels;
        // even XXXHDPI has at most ~1.4 MiB of static ARGB backing memory.
        val r = size * 0.5f
        paint.style = Paint.Style.FILL
        paint.shader = RadialGradient(r * 0.77f, r * 0.67f, r * 1.62f,
            if (active) intArrayOf(0xff234a69.toInt(), 0xff142f4f.toInt(), 0xff0b1d35.toInt())
            else intArrayOf(0xff677481.toInt(), 0xff495661.toInt(), 0xff2c3744.toInt()),
            floatArrayOf(0f, 0.55f, 1f), Shader.TileMode.CLAMP)
        canvas.drawCircle(r, r, r - 1f, paint)
        paint.shader = null
        canvas.save()
        canvas.translate(r, r)
        canvas.scale(r * 0.91f, r * 0.91f)
        val model = scene
        if (model != null) {
            line(canvas, model.gridSegments, if (active) 0x3b7cbdd4 else 0x399ba9b7, 0.008f)
            paint.color = if (active) 0x9b86cad7.toInt() else 0x7596a6b3
            paint.strokeWidth = 0.012f
            paint.strokeCap = Paint.Cap.ROUND
            canvas.drawPoints(model.landPoints, paint)
            // Faint schematic arcs, not per-region connectivity evidence.
            if (active) line(canvas, model.arcSegments, 0x7872d6ee, 0.012f)
            for (marker in model.markers) {
                if (marker.isCurrent && active) {
                    paint.color = 0x4486e3ff
                    canvas.drawCircle(marker.x, marker.y, 0.092f, paint)
                    paint.color = 0xffd7faff.toInt()
                    canvas.drawCircle(marker.x, marker.y, 0.040f, paint)
                } else {
                    paint.color = if (marker.isRear) 0x657baab7 else if (active) 0x9e91e5f5.toInt() else 0x9cc4cdd3.toInt()
                    val radius = if (marker.count > 1) 0.033f else 0.024f
                    if (marker.isRear) { paint.style = Paint.Style.STROKE; paint.strokeWidth = 0.009f }
                    canvas.drawCircle(marker.x, marker.y, radius, paint)
                    paint.style = Paint.Style.FILL
                }
            }
        }
        // Small power glyph preserves discoverability without hiding the map.
        paint.color = if (active) 0xffd7faff.toInt() else 0xffe9eef1.toInt()
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = 0.026f
        paint.strokeCap = Paint.Cap.ROUND
        glyph.set(-0.112f, 0.72f, 0.112f, 0.944f)
        canvas.drawArc(glyph, -137f, -266f, false, paint)
        canvas.drawLine(0f, 0.682f, 0f, 0.824f, paint)
        paint.style = Paint.Style.FILL
        canvas.restore()
    }

    override fun onDraw(canvas: Canvas) {
        if (!globe) { super.onDraw(canvas); return }
        val size = min(width, height)
        if (size <= 0) return
        val cachedSize = min(size, 600)
        if (dirty || staticBitmap == null) {
            val target = Bitmap.createBitmap(cachedSize, cachedSize, Bitmap.Config.ARGB_8888)
            drawStatic(Canvas(target), cachedSize.toFloat())
            staticBitmap = target
            dirty = false
        }
        val left = (width - size) * 0.5f
        val top = (height - size) * 0.5f
        dial.set(left, top, left + size, top + size)
        val now = SystemClock.elapsedRealtime()
        bitmapPaint.alpha = if (transitionUntil > now) (230 + 25 * (1f - (transitionUntil-now)/160f)).toInt().coerceIn(230, 255) else 255
        staticBitmap?.let { canvas.drawBitmap(it, null, dial, bitmapPaint) }
        val model = scene
        if (trafficUntil > now && model != null && canDrawAnimation()) {
            val count = model.writeParticlePositions((frameTime % 1800L) / 1800f, particles)
            canvas.save()
            canvas.translate(width * 0.5f, height * 0.5f)
            canvas.scale(size * 0.455f, size * 0.455f)
            paint.color = Color.WHITE
            // Geometry writes normalized x/y pairs into an existing buffer.
            for (i in 0 until count) canvas.drawCircle(particles[i*2], particles[i*2+1], 0.021f, paint)
            // A one-region catalogue has no schematic links; use a single
            // gentle pulse on the verified selected region instead.
            if (count == 0 && model.centerRegion != null) {
                val phase = (frameTime % 1000L) / 1000f
                paint.color = ((120 * (1f-phase)).toInt() shl 24) or 0x86e3ff
                paint.style = Paint.Style.STROKE
                paint.strokeWidth = 0.012f
                canvas.drawCircle(0f, 0f, 0.06f + phase*0.07f, paint)
                paint.style = Paint.Style.FILL
            }
            canvas.restore()
        }
        if (isPressed || isFocused) {
            paint.color = 0x80ffffff.toInt()
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = 2f * resources.displayMetrics.density
            canvas.drawCircle(width * 0.5f, height * 0.5f, size * 0.47f, paint)
            paint.style = Paint.Style.FILL
        }
    }
}
