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
import com.github.kr328.clash.design.model.HomeGlobeTextureOverlay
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
import kotlin.math.min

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
    private val powerManager = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
    private var globe = false
    private var active = false
    private var regions = emptyList<String>()
    private var current: String? = null
    private var scene: HomeGlobeGeometry.Scene? = null
    private var overlay: HomeGlobeTextureOverlay.Overlay? = null
    private var arcs = emptyList<Path>()
    private var particles = FloatArray(0)

    // One raster rebuild only for camera/size/actual running state changes.
    // Camera/size keys do not change on traffic samples or equal catalogue reads.
    private val rasterGate = HomeGlobeRasterGate()
    private val rasterLock = Mutex()
    private var renderScope: CoroutineScope? = null
    private var renderJob: Job? = null
    private var texture: HomeGlobeTextureRenderer.Texture? = null
    private var staticBitmap: Bitmap? = null
    private var renderedKey: HomeGlobeRasterGate.Key? = null
    private data class Raster(val texture: HomeGlobeTextureRenderer.Texture,val bitmap: Bitmap)
    private var scrollObserver: ViewTreeObserver? = null
    private val scrollListener = ViewTreeObserver.OnScrollChangedListener {
        if (globe) onGlobalVisibilityChanged()
    }

    private var trafficUntil = 0L
    private var transitionUntil = 0L
    private var framePosted = false
    private var lastMotionAllowed = false
    private var lastMotionCheck = 0L
    private var frameTime = 0L
    private val frame = Runnable {
        framePosted = false
        // Check dynamic power saver / platform animator switches during
        // actual bounded animation, not through an idle polling task.
        val now = SystemClock.elapsedRealtime()
        if (now - lastMotionCheck >= 250L) refreshMotionPolicy(now)
        if (!canDrawAnimation()) {
            stopAnimation()
            invalidate()
            return@Runnable
        }
        frameTime = now
        invalidate()
        scheduleFrame()
    }

    /** Idempotent: 1s traffic and 5s route refreshes do not rebuild geometry. */
    fun setGlobe(enabled: Boolean, running: Boolean, regionIds: List<String>, currentRegion: String?) {
        val selected = currentRegion.takeIf { running && enabled }
        val nextRegions = regionIds.distinct().sorted()
        val nextActive = running && enabled
        if (globe == enabled && active == nextActive && regions == nextRegions && current == selected) return
        globe = enabled
        active = nextActive
        regions = nextRegions
        current = selected
        stopAnimation()
        scene = if (globe) HomeGlobeGeometry.build(current, regions, includeLegacySurface = false) else null
        overlay = scene?.let(HomeGlobeTextureOverlay::build)
        particles = FloatArray((overlay?.particleCount ?: 0) * 2)
        arcs = overlay?.arcs.orEmpty().map { a ->
            Path().apply { moveTo(a.x0,a.y0); quadTo(a.cx,a.cy,a.x1,a.y1) }
        }
        if (!globe) texture = null
        updateRasterKey()
        invalidate()
    }

    private fun rasterVisible(): Boolean = globe && isAttachedToWindow && isShown &&
        windowVisibility == View.VISIBLE && hasWindowFocus() && getGlobalVisibleRect(visibleRect)

    private fun updateRasterKey() {
        val center = scene?.center
        val size = min(min(width,height),HomeGlobeSphere.maxSize)
        val key = if (globe && center != null && size > 0)
            HomeGlobeRasterGate.Key(size,center.latitude.toDouble(),center.longitude.toDouble(),active) else null
        if (rasterGate.update(key)) {
            renderJob?.cancel()
            renderJob=null
            staticBitmap=null
            renderedKey=null
            stopAnimation()
        }
        ensureRaster()
    }

    private fun decodeTexture(): HomeGlobeTextureRenderer.Texture {
        val options=BitmapFactory.Options().apply {
            inScaled=false
            inPreferredConfig=Bitmap.Config.ARGB_8888
        }
        val source=requireNotNull(BitmapFactory.decodeResource(resources,R.drawable.home_globe_earth_texture,options))
        try {
            require(source.width==512 && source.height==256)
            val pixels=IntArray(source.width*source.height)
            source.getPixels(pixels,0,source.width,0,0,source.width,source.height)
            return HomeGlobeTextureRenderer.Texture(source.width,source.height,pixels)
        } finally { source.recycle() }
    }

    private fun ensureRaster() {
        val scope=renderScope?:return
        val ticket=rasterGate.begin(rasterVisible())?:return
        val previousTexture=texture
        renderJob=scope.launch {
            val result=try {
                withContext(Dispatchers.Default) {
                    rasterLock.withLock {
                        ensureActive()
                        val source=previousTexture?:decodeTexture()
                        ensureActive()
                        val key=ticket.key
                        val pixels=HomeGlobeTextureRenderer.render(key.size,source,
                            HomeGlobeSphere.Camera(key.latitude,key.longitude),key.running,
                            checkCancelled={ensureActive()})
                        ensureActive()
                        Raster(source,Bitmap.createBitmap(pixels,key.size,key.size,Bitmap.Config.ARGB_8888))
                    }
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { null } // neutral fallback, no misleading old texture or retry loop
            if (!rasterGate.finish(ticket,rasterVisible())) return@launch
            if (result != null) {
                texture=result.texture
                staticBitmap=result.bitmap
                renderedKey=ticket.key
                refreshMotionPolicy(SystemClock.elapsedRealtime())
                if (active && canDrawAnimation()) {
                    frameTime=SystemClock.elapsedRealtime()
                    transitionUntil=frameTime+160L
                    scheduleFrame()
                }
            }
            invalidate()
        }
    }

    private fun cancelRasterPending() {
        rasterGate.cancelPending()
        renderJob?.cancel()
        renderJob=null
    }

    private fun onGlobalVisibilityChanged() {
        if (!rasterVisible()) {
            cancelRasterPending()
            clearTraffic()
        } else ensureRaster()
    }

    fun acceptsTrafficSamples(): Boolean {
        refreshMotionPolicy(SystemClock.elapsedRealtime())
        return current != null && scene?.centerRegion != null && canDrawAnimation()
    }

    fun observeTraffic(moving: Boolean) {
        refreshMotionPolicy(SystemClock.elapsedRealtime())
        if (!moving || !active || current == null || scene?.centerRegion == null || !canDrawAnimation()) {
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

    private fun refreshMotionPolicy(now: Long) {
        // Avoid polling the PowerManager / system settings every animation
        // frame; check on real samples and at most four times/second in motion.
        if (now - lastMotionCheck < 250L && lastMotionCheck != 0L) return
        lastMotionCheck = now
        lastMotionAllowed = systemMotionAllowed()
    }

    private fun systemMotionAllowed(): Boolean {
        if (powerManager?.isPowerSaveMode == true) return false
        return if (Build.VERSION.SDK_INT >= 26) ValueAnimator.areAnimatorsEnabled() else runCatching {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
        }.getOrDefault(false)
    }

    private fun canDrawAnimation(): Boolean = active && lastMotionAllowed && rasterVisible() &&
        staticBitmap != null && renderedKey == rasterGate.desired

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

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        renderScope=CoroutineScope(SupervisorJob()+Dispatchers.Main.immediate)
        scrollObserver=viewTreeObserver.also{it.addOnScrollChangedListener(scrollListener)}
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
        scrollObserver?.takeIf{it.isAlive}?.removeOnScrollChangedListener(scrollListener)
        scrollObserver=null
        stopAnimation()
        cancelRasterPending()
        rasterGate.update(null)
        renderScope?.cancel()
        renderScope=null
        staticBitmap=null
        renderedKey=null
        texture=null
        super.onDetachedFromWindow()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w,h,oldw,oldh)
        if (globe) updateRasterKey()
    }

    private fun drawOverlay(canvas:Canvas) {
        val view=overlay?:return
        paint.style=Paint.Style.STROKE
        paint.strokeCap=Paint.Cap.ROUND
        paint.strokeWidth=.010f
        if (active) {
            paint.color=0x73284248
            for (path in arcs) canvas.drawPath(path,paint)
        }
        paint.style=Paint.Style.FILL
        for(marker in view.markers) {
            if(marker.isCurrent && active) {
                paint.color=0x30243439
                canvas.drawCircle(marker.x,marker.y,.090f,paint)
                paint.color=Color.WHITE
                canvas.drawCircle(marker.x,marker.y,.056f,paint)
                paint.color=currentColor
                canvas.drawCircle(marker.x,marker.y,.037f,paint)
            } else {
                paint.color=if(!active) 0x80404549.toInt()
                    else if(marker.isRear) 0x70273a40 else 0xb3273a40.toInt()
                val radius=if(marker.count>1).033f else .022f
                if(marker.isRear || marker.count>1) {
                    // A hollow ring explicitly represents a rear direction or
                    // an aggregate of actual labels, not a fabricated point.
                    paint.style=Paint.Style.STROKE
                    paint.strokeWidth=.010f
                }
                canvas.drawCircle(marker.x,marker.y,radius,paint)
                paint.style=Paint.Style.FILL
            }
        }
    }

    override fun onDraw(canvas: Canvas) {
        if (!globe) { super.onDraw(canvas); return }
        val size=min(width,height)
        if(size<=0)return
        val radius=(size*HomeGlobeSphere.diameterFraction*.5).toFloat()
        val left=(width-size)*.5f
        val top=(height-size)*.5f
        dial.set(left,top,left+size,top+size)
        val bitmap=staticBitmap.takeIf{renderedKey==rasterGate.desired}
        val now=SystemClock.elapsedRealtime()
        if(bitmap==null) {
            // No stale continent or selected label while rebuilding / detached.
            paint.style=Paint.Style.FILL
            paint.color=if(active) 0xffb8c1c7.toInt() else 0xffd4d4d4.toInt()
            canvas.drawCircle(width*.5f,height*.5f,radius,paint)
            ensureRaster()
        } else {
            bitmapPaint.alpha=if(transitionUntil>now)
                (235+20*(1f-(transitionUntil-now)/160f)).toInt().coerceIn(235,255) else 255
            canvas.drawBitmap(bitmap,null,dial,bitmapPaint)
            canvas.save()
            canvas.translate(width*.5f,height*.5f)
            canvas.scale(radius,radius)
            drawOverlay(canvas)
            val view=overlay
            if(trafficUntil>now && view!=null && canDrawAnimation()) {
                val count=view.writeParticles((frameTime%1800L)/1800f,particles)
                paint.color=currentColor
                for(i in 0 until count)canvas.drawCircle(particles[i*2],particles[i*2+1],.017f,paint)
                if(count==0 && scene?.centerRegion!=null) {
                    val phase=(frameTime%1000L)/1000f
                    paint.alpha=(140*(1f-phase)).toInt()
                    paint.style=Paint.Style.STROKE
                    paint.strokeWidth=.010f
                    canvas.drawCircle(0f,0f,.075f+phase*.055f,paint)
                    paint.style=Paint.Style.FILL
                }
            }
            canvas.restore()
        }
        // The whole globe remains the single ImageButton; no second small
        // power glyph or hit target. Existing click text/TalkBack is unchanged.
        if (isPressed || isFocused) {
            paint.color=focusColor
            paint.alpha=128
            paint.style=Paint.Style.STROKE
            paint.strokeWidth=2f*resources.displayMetrics.density
            canvas.drawCircle(width*.5f,height*.5f,radius+size*.006f,paint)
            paint.style=Paint.Style.FILL
        }
    }
}
