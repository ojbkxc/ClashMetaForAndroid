package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.os.Build
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.view.View
import com.github.kr328.clash.common.compat.getDrawableCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.RouteCardLayout
import com.github.kr328.clash.design.model.RouteLatencyLabel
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
    private val titlePaint = TextPaint(Paint.ANTI_ALIAS_FLAG)
    private var titleLayout: StaticLayout? = null
    private var lastTitle = ""
    private var lastTitleWidth = -1
    private var lastTitleSize = -1f
    private var lastTitleRows = -1
    private var cachedTitleMetricSize = -1f
    private var cachedTitleRowHeight = 0f
    private var cachedProtocolWidth = 0f
    private var cachedCompactBadgeWidth = 0f
    private var cachedSubMetricSize = -1f
    private var cachedSubAscent = 0f
    private var cachedSubHeight = 0f
    private var cachedDelayMetricSize = -1f
    private var cachedDelayAscent = 0f
    private var cachedDelayHeight = 0f

    constructor(context: Context) : this(context, ProxyViewConfig(context, 2))

    private fun ensureMetrics(cfg: ProxyViewConfig) {
        if (cachedTitleMetricSize != cfg.textSize) {
            titlePaint.textSize = cfg.textSize
            titlePaint.isFakeBoldText = true
            val fm = titlePaint.fontMetrics
            cachedTitleRowHeight = ceil(fm.bottom - fm.top)
            cachedTitleMetricSize = cfg.textSize
        }
        if (cachedSubMetricSize != cfg.subtitleTextSize) {
            textPaint.textSize = cfg.subtitleTextSize
            val fm = textPaint.fontMetrics
            cachedSubAscent = fm.ascent
            cachedSubHeight = fm.descent - fm.ascent
            textPaint.isFakeBoldText = false
            cachedProtocolWidth = maxOf(textPaint.measureText("AnyTLS"),
                textPaint.measureText("VLESS"), textPaint.measureText("HY2"))
            cachedSubMetricSize = cfg.subtitleTextSize
        }
        if (cachedDelayMetricSize != cfg.delayTextSize) {
            textPaint.textSize = cfg.delayTextSize
            val fm = textPaint.fontMetrics
            cachedDelayAscent = fm.ascent
            cachedDelayHeight = fm.descent - fm.ascent
            textPaint.isFakeBoldText = true
            cachedCompactBadgeWidth = maxOf(
                textPaint.measureText(context.getString(R.string.route_card_proxy_ms, 9999)),
                textPaint.measureText(context.getString(R.string.route_card_website_failed)),
                textPaint.measureText(context.getString(R.string.route_rtt_failed_short))
            ) + cfg.badgePaddingH * 2
            textPaint.isFakeBoldText = false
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

    private fun checkSlot(state: ProxyViewState): Float =
        state.config.checkSize + state.config.checkGap

    private fun titleFor(state: ProxyViewState, inner: Float): StaticLayout {
        val cfg = state.config
        val width = (inner - checkSlot(state)).toInt().coerceAtLeast(1)
        if (titleLayout == null || lastTitle != state.title || lastTitleWidth != width ||
            lastTitleSize != cfg.textSize || lastTitleRows != cfg.titleRows) {
            titlePaint.textSize = cfg.textSize
            titlePaint.isFakeBoldText = true
            val name = state.title.replace('\n', ' ').replace('\r', ' ')
            titleLayout = if (Build.VERSION.SDK_INT >= 23) {
                val builder = StaticLayout.Builder.obtain(name, 0, name.length, titlePaint, width)
                    .setIncludePad(false).setMaxLines(cfg.titleRows).setEllipsize(TextUtils.TruncateAt.END)
                // Do not let an individual fallback font's metrics change a
                // row's layout. The fixed title slot reserves full font height.
                if (Build.VERSION.SDK_INT >= 28) builder.setUseLineSpacingFromFallbacks(false)
                builder.build()
            } else {
                // API 21–22 still get the full card width, with a safe one-line fallback.
                val title = TextUtils.ellipsize(name, titlePaint, width.toFloat(), TextUtils.TruncateAt.END)
                @Suppress("DEPRECATION")
                StaticLayout(title, titlePaint, width, Layout.Alignment.ALIGN_NORMAL, 1f, 0f, false)
            }
            lastTitle = state.title
            lastTitleWidth = width
            lastTitleSize = cfg.textSize
            lastTitleRows = cfg.titleRows
        }
        titlePaint.color = state.controls
        return checkNotNull(titleLayout)
    }

    private fun stackBadge(inner: Float, cfg: ProxyViewConfig) =
        RouteCardLayout.stackCompactFooter(inner, cachedProtocolWidth, cachedCompactBadgeWidth, cfg.textMargin)

    private fun titleHeight(cfg: ProxyViewConfig) = cachedTitleRowHeight * cfg.titleRows

    private fun footerHeight(cfg: ProxyViewConfig, stacked: Boolean): Float {
        val subtitle = ceil(cachedSubHeight)
        val badge = ceil(cachedDelayHeight + cfg.badgePaddingV * 2)
        return if (stacked) subtitle + badge + cfg.textMargin * .35f else maxOf(subtitle, badge)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val state = state ?: return super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        ensureMetrics(state.config)

        val width = when (MeasureSpec.getMode(widthMeasureSpec)) {
            MeasureSpec.UNSPECIFIED -> resources.displayMetrics.widthPixels
            MeasureSpec.AT_MOST, MeasureSpec.EXACTLY -> MeasureSpec.getSize(widthMeasureSpec)
            else -> throw IllegalArgumentException("invalid measure spec")
        }

        // Title always spans the card. Only the protocol/secondary footer shares space with latency.
        val cfg = state.config
        val inner = (width - 2 * (cfg.layoutPadding + cfg.contentPadding)).coerceAtLeast(0f)
        val titleHeight = titleHeight(cfg)
        val footerHeight = footerHeight(cfg, stackBadge(inner, cfg))
        val gap = cfg.textMargin * .5f
        val expectedHeight = ceil(2 * (cfg.layoutPadding + cfg.verticalContentPadding) +
            titleHeight + gap + footerHeight).toInt().coerceAtLeast(cfg.minTouchHeight)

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
        // Differentiate selection even when the two neutral surface colors look alike.
        if (state.isSelected || state.automaticGroup) {
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = resources.displayMetrics.density
            paint.color = state.controls
            // Automatic policies get a quiet outline, while the confirmed
            // selection has its stronger outline and explicit check.
            paint.alpha = if (state.isSelected) 95 else 38
            canvas.drawPath(path, paint)
        }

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
        val direct = when (row.displayLatency.direct) {
            RouteLatencyLabel.Hidden -> ""
            RouteLatencyLabel.Numeric -> context.getString(
                if (proxy.nodeDelayKind == "tcp") R.string.node_tcp_latency_ms else R.string.node_quic_latency_ms,
                proxy.nodeDelay
            )
            RouteLatencyLabel.Failed -> context.getString(R.string.route_rtt_failed)
            RouteLatencyLabel.Pending -> context.getString(R.string.route_rtt_pending)
            RouteLatencyLabel.Unsupported -> context.getString(R.string.route_rtt_unsupported)
            RouteLatencyLabel.Unavailable -> context.getString(R.string.route_rtt_unavailable)
            RouteLatencyLabel.Unknown -> context.getString(R.string.node_latency_unknown)
        }
        val fallback = row.displayLatency.proxyMs?.let { context.getString(R.string.route_proxy_latency_description, it) }
            ?: if (row.displayLatency.proxyFailed) context.getString(R.string.route_proxy_failed_description) else ""
        val description = listOf(row.title, row.subtitleDescription, direct, fallback).filter { it.isNotBlank() }.joinToString(", ")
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
        val stack = stackBadge(innerWidth, cfg)
        val title = titleFor(state, innerWidth)
        val titleHeight = titleHeight(cfg)
        val footerHeight = footerHeight(cfg, stack)
        val gap = cfg.textMargin * .5f
        val blockTop = (height - titleHeight - gap - footerHeight) / 2f
        val titleTop = blockTop + ((titleHeight - title.height) / 2f).coerceAtLeast(0f)
        val footerTop = blockTop + titleHeight + gap

        // The whole grid switches to a stacked footer at narrow widths or
        // large font sizes, not just cards with long measurements.
        var reservedRight = 0f
        if (state.delayText.isNotEmpty()) {
            textPaint.textSize = cfg.delayTextSize
            textPaint.isFakeBoldText = true
            val badgeW = RouteCardLayout.compactBadgeSlot(innerWidth, badgeWidth,
                cachedProtocolWidth, cfg.textMargin, stack)
            val badgeH = cachedDelayHeight + cfg.badgePaddingV * 2
            val badgeLeft = innerRight - badgeW
            val badgeRight = badgeLeft + badgeW
            val badgeTop = if (stack) footerTop + footerHeight - badgeH else footerTop + (footerHeight - badgeH) / 2f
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

        // The title is independent of the measurement; only larger-font cards
        // reserve an extra title row, and every card reserves that same row.
        canvas.save()
        canvas.translate(innerLeft, titleTop)
        title.draw(canvas)
        canvas.restore()

        // Explicit check rather than asking users to infer selection from a color.
        if (state.isSelected) {
            val size = cfg.checkSize
            val top = titleTop + ((title.getLineBottom(0) - size) / 2f)
            paint.reset()
            paint.isAntiAlias = true
            paint.color = state.controls
            paint.strokeWidth = cfg.checkStroke
            paint.strokeCap = Paint.Cap.ROUND
            val checkLeft = innerRight - size
            canvas.drawLine(checkLeft + size * .14f, top + size * .5f,
                checkLeft + size * .40f, top + size * .77f, paint)
            canvas.drawLine(checkLeft + size * .40f, top + size * .77f,
                checkLeft + size * .90f, top + size * .23f, paint)
        }

        // The badge reserves width only after the stock protocol label fits.
        // Longer custom subtitles ellipsize, with the full text in accessibility.
        val subtitleWidth = (innerWidth - reservedRight).coerceAtLeast(0f)
        textPaint.textSize = cfg.subtitleTextSize
        textPaint.color = state.subtitleColor
        textPaint.isFakeBoldText = false
        val subtitle = state.ellipsizedSubtitle(subtitleWidth, textPaint)
        val subtitleTop = if (stack && state.delayText.isNotEmpty()) footerTop else footerTop + (footerHeight - cachedSubHeight) / 2f
        canvas.drawText(subtitle, 0, subtitle.length, innerLeft, subtitleTop - cachedSubAscent, textPaint)
    }
}
