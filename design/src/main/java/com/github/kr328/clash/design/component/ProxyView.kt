package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.text.TextPaint
import android.view.View
import com.github.kr328.clash.common.compat.getDrawableCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.RouteCardLayout
import kotlin.math.ceil

class ProxyView(
    context: Context,
    config: ProxyViewConfig,
) : View(context) {

    init {
        background = context.getDrawableCompat(config.clickableBackground)
    }

    var state: ProxyViewState? = null
    // Keep drawing resources on recycled views, not every route in the subscription.
    private val paint = Paint()
    private val rectF = android.graphics.RectF()
    private val path = Path()
    private var pathWidth = -1f
    private var pathHeight = -1f
    private var pathRadius = -1f
    private var pathPad = -1f
    private var measuredDelay = ""
    private var measuredDelaySize = 0f
    private var delayWidth = 0f
    private val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG)

    // Cached font metrics keyed by text size to avoid repeated lookups on every draw
    private var cachedTitleMetricSize = -1f
    private var cachedTitleAscent = 0f
    private var cachedTitleHeight = 0f
    private var cachedSubMetricSize = -1f
    private var cachedSubAscent = 0f
    private var cachedSubHeight = 0f
    private var cachedDelayMetricSize = -1f
    private var cachedDelayAscent = 0f
    private var cachedDelayHeight = 0f

    constructor(context: Context) : this(context, ProxyViewConfig(context, 2))

    private fun ensureMetrics(cfg: ProxyViewConfig) {
        if (cachedTitleMetricSize != cfg.textSize) {
            textPaint.textSize = cfg.textSize
            val fm = textPaint.fontMetrics
            cachedTitleAscent = fm.ascent
            cachedTitleHeight = fm.descent - fm.ascent
            cachedTitleMetricSize = cfg.textSize
        }
        if (cachedSubMetricSize != cfg.subtitleTextSize) {
            textPaint.textSize = cfg.subtitleTextSize
            val fm = textPaint.fontMetrics
            cachedSubAscent = fm.ascent
            cachedSubHeight = fm.descent - fm.ascent
            cachedSubMetricSize = cfg.subtitleTextSize
        }
        if (cachedDelayMetricSize != cfg.delayTextSize) {
            textPaint.textSize = cfg.delayTextSize
            val fm = textPaint.fontMetrics
            cachedDelayAscent = fm.ascent
            cachedDelayHeight = fm.descent - fm.ascent
            cachedDelayMetricSize = cfg.delayTextSize
        }
    }

    private fun badgeWidth(state: ProxyViewState): Float {
        if (state.delayText.isEmpty()) return 0f
        val cfg = state.config
        if (measuredDelay != state.delayText || measuredDelaySize != cfg.delayTextSize) {
            measuredDelay = state.delayText
            measuredDelaySize = cfg.delayTextSize
            textPaint.textSize = cfg.delayTextSize
            textPaint.isFakeBoldText = true
            delayWidth = textPaint.measureText(measuredDelay)
            textPaint.isFakeBoldText = false
        }
        return delayWidth + cfg.badgePaddingH * 2
    }

    private fun stackBadge(inner: Float, badge: Float, cfg: ProxyViewConfig) =
        RouteCardLayout.stackLatency(inner, badge, cfg.textMargin + cfg.checkSize + cfg.checkGap, cfg.textSize)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val state = state ?: return super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        ensureMetrics(state.config)

        val width = when (MeasureSpec.getMode(widthMeasureSpec)) {
            MeasureSpec.UNSPECIFIED -> resources.displayMetrics.widthPixels
            MeasureSpec.AT_MOST, MeasureSpec.EXACTLY -> MeasureSpec.getSize(widthMeasureSpec)
            else -> throw IllegalArgumentException("invalid measure spec")
        }

        // Use FontMetrics so CJK glyphs and large system fonts are never clipped vertically
        val titleHeight = ceil(cachedTitleHeight)
        val subHeight = ceil(cachedSubHeight)

        val cfg = state.config
        val inner = width - 2 * (cfg.layoutPadding + cfg.contentPadding)
        val extra = if (stackBadge(inner, badgeWidth(state), cfg))
            ceil(cachedDelayHeight + cfg.badgePaddingV * 2 + cfg.textMargin * .5f) else 0f
        val expectedHeight = (state.config.layoutPadding * 2 +
            state.config.contentPadding * 2 +
            titleHeight +
            subHeight + extra +
            state.config.textMargin * 0.5f).toInt()

        val height = when (MeasureSpec.getMode(heightMeasureSpec)) {
            MeasureSpec.UNSPECIFIED -> expectedHeight
            MeasureSpec.AT_MOST -> expectedHeight.coerceAtMost(MeasureSpec.getSize(heightMeasureSpec))
            MeasureSpec.EXACTLY -> MeasureSpec.getSize(heightMeasureSpec)
            else -> throw IllegalArgumentException("invalid measure spec")
        }

        setMeasuredDimension(width, height)
    }

    override fun draw(canvas: Canvas) {
        val state = state ?: return super.draw(canvas)

        if (state.update(false)) {
            postInvalidateOnAnimation()
        }

        val width = width.toFloat()
        val height = height.toFloat()
        val pad = state.config.layoutPadding
        val radius = state.config.cardRadius

        if (pathWidth != width || pathHeight != height || pathRadius != radius || pathPad != pad) {
            pathWidth = width
            pathHeight = height
            pathRadius = radius
            pathPad = pad
            rectF.set(pad, pad, width - pad, height - pad)
            path.rewind()
            path.addRoundRect(rectF, radius, radius, Path.Direction.CW)
        }

        paint.reset()
        paint.isAntiAlias = true
        paint.style = Paint.Style.FILL
        paint.color = state.background
        canvas.drawPath(path, paint)

        canvas.save()
        canvas.clipPath(path)
        super.draw(canvas)
        canvas.restore()
    }

    fun updateState(snap: Boolean): Boolean {
        return state?.update(snap) ?: false
    }

    /** Refresh accessibility alongside the confirmed selection/link label on already-bound rows. */
    fun refreshSemantics() {
        val row = state ?: return
        row.update(false)
        val proxy = row.proxy
        val direct = when {
            proxy.isGroup -> ""
            proxy.nodeDelay in 1 until 0xffff && proxy.nodeDelayKind == "tcp" ->
                context.getString(R.string.node_tcp_latency_ms, proxy.nodeDelay)
            proxy.nodeDelay in 1 until 0xffff && proxy.nodeDelayKind == "quic" ->
                context.getString(R.string.node_quic_latency_ms, proxy.nodeDelay)
            proxy.nodeTestState == "failed" -> context.getString(R.string.route_rtt_failed)
            proxy.nodeTestState == "pending" -> context.getString(R.string.route_rtt_pending)
            proxy.nodeTestState == "unsupported" -> context.getString(R.string.route_rtt_unsupported)
            else -> context.getString(R.string.node_latency_unknown)
        }
        val description = listOf(row.title, row.subtitle, direct).filter { it.isNotBlank() }.joinToString(", ")
        if (contentDescription != description) contentDescription = description
        isSelected = row.isSelected
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)

        val state = state ?: return
        val cfg = state.config
        ensureMetrics(cfg)

        val width = width.toFloat()
        val height = height.toFloat()
        val pad = cfg.layoutPadding
        val cPad = cfg.contentPadding

        val innerLeft = pad + cPad
        val innerRight = width - pad - cPad

        val innerWidth = (innerRight - innerLeft).coerceAtLeast(0f)
        val badgeWidth = badgeWidth(state)
        val stack = stackBadge(innerWidth, badgeWidth, cfg)
        val stackedHeight = if (stack) cachedDelayHeight + cfg.badgePaddingV * 2 + cfg.textMargin * .5f else 0f

        // On a narrow card, put the full measurement below the label rather than hiding either.
        var reservedRight = 0f
        if (state.delayText.isNotEmpty()) {
            textPaint.textSize = cfg.delayTextSize
            textPaint.isFakeBoldText = true
            val badgeW = badgeWidth.coerceAtMost(innerWidth)
            val badgeH = cachedDelayHeight + cfg.badgePaddingV * 2
            val badgeLeft = if (stack) innerLeft else innerRight - badgeW
            val badgeRight = badgeLeft + badgeW
            val badgeTop = if (stack) height - pad - cPad - badgeH else (height - badgeH) / 2f
            val badgeBottom = badgeTop + badgeH

            if (state.delayBadgeBg != 0) {
                paint.reset()
                paint.isAntiAlias = true
                paint.style = Paint.Style.FILL
                paint.color = state.delayBadgeBg
                rectF.set(badgeLeft, badgeTop, badgeRight, badgeBottom)
                canvas.drawRoundRect(rectF, cfg.badgeRadius, cfg.badgeRadius, paint)
            }

            textPaint.color = if (state.delayTextColor != 0) state.delayTextColor else state.controls
            val baseline = badgeTop + cfg.badgePaddingV - cachedDelayAscent
            // Extreme font/display scales can exceed even a separate line. Keep every digit visible.
            val padding = RouteCardLayout.horizontalPadding(badgeW, cfg.badgePaddingH)
            textPaint.textScaleX = RouteCardLayout.latencyScale(badgeW, padding, delayWidth)
            canvas.drawText(state.delayText, badgeLeft + padding, baseline, textPaint)
            textPaint.textScaleX = 1f
            textPaint.isFakeBoldText = false

            if (!stack) reservedRight = badgeW + cfg.textMargin
        }

        val checkSlot = if (state.isSelected) cfg.checkSize + cfg.checkGap else 0f
        val maxTextWidth = (innerRight - innerLeft - reservedRight - checkSlot).coerceAtLeast(0f)

        state.ensureEllipsized(
            maxWidth = maxTextWidth,
            textPaint = textPaint,
            titleSize = cfg.textSize,
            titleBold = state.isSelected,
            subtitleSize = cfg.subtitleTextSize,
        )

        val gap = cfg.textMargin * 0.35f
        val blockTop = (height - stackedHeight - (cachedTitleHeight + gap + cachedSubHeight)) / 2f

        // Title using cached ellipsized text
        val ellipsizedTitle = state.cachedEllipsizedTitle
        textPaint.textSize = cfg.textSize
        textPaint.isFakeBoldText = state.isSelected
        textPaint.color = state.controls
        canvas.drawText(
            ellipsizedTitle,
            0,
            ellipsizedTitle.length,
            innerLeft + checkSlot,
            blockTop - cachedTitleAscent,
            textPaint
        )
        textPaint.isFakeBoldText = false

        // Explicit check rather than asking users to infer selection from a color.
        if (state.isSelected) {
            val size = cfg.checkSize
            val top = blockTop + (cachedTitleHeight - size) / 2f
            paint.reset()
            paint.isAntiAlias = true
            paint.color = state.controls
            paint.strokeWidth = cfg.checkStroke
            paint.strokeCap = Paint.Cap.ROUND
            canvas.drawLine(innerLeft + size * .14f, top + size * .5f,
                innerLeft + size * .40f, top + size * .77f, paint)
            canvas.drawLine(innerLeft + size * .40f, top + size * .77f,
                innerLeft + size * .90f, top + size * .23f, paint)
        }

        // Subtitle using cached ellipsized text
        val ellipsizedSubtitle = state.cachedEllipsizedSubtitle
        textPaint.textSize = cfg.subtitleTextSize
        textPaint.color = state.subtitleColor
        canvas.drawText(
            ellipsizedSubtitle,
            0,
            ellipsizedSubtitle.length,
            innerLeft + checkSlot,
            blockTop + cachedTitleHeight + gap - cachedSubAscent,
            textPaint
        )
    }
}