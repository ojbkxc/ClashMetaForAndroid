package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.os.Build
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.view.View
import androidx.recyclerview.widget.GridLayoutManager
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.common.compat.getDrawableCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.RouteCardLayout
import com.github.kr328.clash.design.model.RouteCardTitle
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
    private var actualConfig: ProxyViewConfig? = null
    private val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG)

    // Cached font metrics keyed by text size to avoid repeated lookups on every draw
    private val titlePaint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }
    private var titleLayout: StaticLayout? = null
    private var lastTitle = ""
    private var lastTitleWidth = -1
    private var lastTitleSize = -1f
    private var lastTitleRows = -1
    private var cachedTitleMetricSize = -1f
    private var cachedTitleRowHeight = 0f
    private var cachedProtocolWidth = 0f
    private var cachedCompactBadgeWidth = 0f
    private var cachedPreferredBadgeWidth = 0f
    private var lastBadgeText = ""
    private var lastBadgeCompact = ""
    private var lastBadgeWidth = -1f
    private var lastBadgeSize = -1f
    private var cachedBadgeLabel = ""
    private var cachedSubMetricSize = -1f
    private var cachedSubAscent = 0f
    private var cachedSubHeight = 0f
    private var cachedDelayMetricSize = -1f
    private var cachedDelayAscent = 0f
    private var cachedDelayHeight = 0f
    private var measuredFooterWidth = -1
    private var measuredFooterColumns = -1
    private var measuredFooterStack = false

    constructor(context: Context) : this(context, ProxyViewConfig(context, 2))

    // The stored preference can be three columns while a narrow, large-font
    // pane actually renders two. GridLayoutManager supplies the measured span
    // before measuring a child, so use the style for the actual geometry.
    private fun cardConfig(state: ProxyViewState): ProxyViewConfig {
        val span = (layoutParams as? GridLayoutManager.LayoutParams)?.spanSize
        val columns = when (span) {
            2 -> 3
            3 -> 2
            else -> state.config.proxyLine
        }
        if (columns == state.config.proxyLine) return state.config
        val cached = actualConfig
        if (cached != null && cached.proxyLine == columns) return cached
        return ProxyViewConfig(state.config.context, columns).also { actualConfig = it }
    }

    private fun ensureMetrics(cfg: ProxyViewConfig) {
        if (cachedTitleMetricSize != cfg.textSize) {
            titlePaint.textSize = cfg.textSize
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
            // The narrow footer uses the known compact alternatives, not
            // the widest optional explanatory text. When there is room,
            // reserve a larger slot and prefer the full explanatory label.
            cachedCompactBadgeWidth = listOf(
                context.getString(R.string.route_card_direct_ms, 65534),
                context.getString(R.string.route_card_proxy_ms_compact, 65534),
                context.getString(R.string.route_card_direct_and_website_failed_compact, 65534),
                context.getString(R.string.route_card_website_failed),
                context.getString(R.string.route_rtt_failed_short),
                context.getString(R.string.route_card_untested),
                context.getString(R.string.route_rtt_unsupported_short),
                context.getString(R.string.route_rtt_unavailable_short),
                context.getString(R.string.route_card_testing),
            ).maxOf { textPaint.measureText(it) } + cfg.badgePaddingH * 2
            cachedPreferredBadgeWidth = maxOf(cachedCompactBadgeWidth,
                textPaint.measureText(context.getString(R.string.route_card_proxy_ms, 65534)) + cfg.badgePaddingH * 2,
                textPaint.measureText(context.getString(R.string.route_card_direct_and_website_failed, 65534)) + cfg.badgePaddingH * 2)
            textPaint.isFakeBoldText = false
            cachedDelayMetricSize = cfg.delayTextSize
        }
    }

    private fun badgeText(state: ProxyViewState, width: Float, cfg: ProxyViewConfig): String {
        textPaint.textSize = cfg.delayTextSize
        textPaint.isFakeBoldText = true
        val available = (width - RouteCardLayout.horizontalPadding(width, cfg.badgePaddingH) * 2).coerceAtLeast(0f)
        val preferred = state.delayText
        val compact = state.compactDelayText
        if (preferred == lastBadgeText && compact == lastBadgeCompact &&
            available == lastBadgeWidth && cfg.delayTextSize == lastBadgeSize) return cachedBadgeLabel
        val label = when {
            textPaint.measureText(preferred) <= available -> preferred
            textPaint.measureText(compact) <= available -> compact
            // Outside supported widths/font sizes, prefer a legible
            // ellipsis rather than squeezing digits. Full value in TalkBack.
            else -> TextUtils.ellipsize(compact, textPaint, available, TextUtils.TruncateAt.END).toString()
        }
        lastBadgeText = preferred
        lastBadgeCompact = compact
        lastBadgeWidth = available
        lastBadgeSize = cfg.delayTextSize
        cachedBadgeLabel = label
        return label
    }

    private fun checkSlot(cfg: ProxyViewConfig): Float = cfg.checkSize + cfg.checkGap

    private fun titleFor(state: ProxyViewState, inner: Float, cfg: ProxyViewConfig): StaticLayout {
        val width = (inner - checkSlot(cfg)).toInt().coerceAtLeast(1)
        if (titleLayout == null || lastTitle != state.title || lastTitleWidth != width ||
            lastTitleSize != cfg.textSize || lastTitleRows != cfg.titleRows) {
            titlePaint.textSize = cfg.textSize
            val name = RouteCardTitle.fit(state.title, width.toFloat(), cfg.titleRows) { titlePaint.measureText(it) }
            titleLayout = if (Build.VERSION.SDK_INT >= 23) {
                val builder = StaticLayout.Builder.obtain(name, 0, name.length, titlePaint, width)
                    .setIncludePad(false).setMaxLines(cfg.titleRows).setEllipsize(TextUtils.TruncateAt.END)
                // Do not let an individual fallback font's metrics change a
                // row's layout. The fixed title slot reserves full font height.
                if (Build.VERSION.SDK_INT >= 28) builder.setUseLineSpacingFromFallbacks(false)
                builder.build()
            } else {
                // API 21–22 still get the full card width, with a safe one-line fallback.
                val title = name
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

    private fun uniformInner(width: Int, cfg: ProxyViewConfig): Float {
        val page = parent as? RecyclerView
        val pageInner = if (page != null) page.measuredWidth - page.paddingLeft - page.paddingRight else 0
        val uniform = RouteCardLayout.uniformCardWidth(width, pageInner, cfg.proxyLine)
        return (uniform - 2 * (cfg.layoutPadding + cfg.contentPadding)).coerceAtLeast(0f)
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
        val cfg = cardConfig(state)
        ensureMetrics(cfg)

        val width = when (MeasureSpec.getMode(widthMeasureSpec)) {
            MeasureSpec.UNSPECIFIED -> resources.displayMetrics.widthPixels
            MeasureSpec.AT_MOST, MeasureSpec.EXACTLY -> MeasureSpec.getSize(widthMeasureSpec)
            else -> throw IllegalArgumentException("invalid measure spec")
        }

        // Title always spans the card. Only the protocol/secondary footer shares space with latency.
        val inner = uniformInner(width, cfg)
        val titleHeight = titleHeight(cfg)
        val stacked = stackBadge(inner, cfg)
        measuredFooterWidth = width
        measuredFooterColumns = cfg.proxyLine
        measuredFooterStack = stacked
        val footerHeight = footerHeight(cfg, stacked)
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
        val cfg = cardConfig(state)
        val pad = cfg.layoutPadding
        val radius = cfg.cardRadius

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
        val rawName = proxy.name.takeIf { it != row.title }.orEmpty()
        val selection = if (row.selectionPending) context.getString(R.string.route_card_switching) else ""
        val testing = if (row.testing) context.getString(R.string.route_card_testing) else ""
        val description = listOf(row.title, rawName, row.subtitleDescription, direct, fallback,
            selection, testing).filter { it.isNotBlank() }.joinToString(", ")
        if (contentDescription != description) contentDescription = description
        isSelected = row.isSelected
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)

        val state = state ?: return
        val cfg = cardConfig(state)
        ensureMetrics(cfg)

        val width = width.toFloat()
        val height = height.toFloat()
        val pad = cfg.layoutPadding
        val cPad = cfg.contentPadding

        val innerLeft = pad + cPad
        val innerRight = width - pad - cPad

        val innerWidth = (innerRight - innerLeft).coerceAtLeast(0f)
        // Follow the measurement's decision. During the initial layout or
        // a pane resize the parent may report a new width after measuring
        // this child; drawing an extra line before remeasure would clip it.
        val stack = if (measuredFooterWidth == this.width && measuredFooterColumns == cfg.proxyLine)
            measuredFooterStack else stackBadge(uniformInner(this.width, cfg), cfg)
        val title = titleFor(state, innerWidth, cfg)
        val titleHeight = titleHeight(cfg)
        val footerHeight = footerHeight(cfg, stack)
        val gap = cfg.textMargin * .5f
        val blockTop = (height - titleHeight - gap - footerHeight) / 2f
        // Align names to the same first-line baseline even when larger fonts
        // reserve a second line. The short names should not float lower.
        val titleTop = blockTop
        val footerTop = blockTop + titleHeight + gap

        // The whole grid switches to a stacked footer at narrow widths or
        // large font sizes, not just cards with long measurements.
        var reservedRight = 0f
        if (state.delayText.isNotEmpty()) {
            textPaint.textSize = cfg.delayTextSize
            textPaint.isFakeBoldText = true
            // Reserve the same slot for every remote node at this width.
            // Website fallback and failure text cannot reflow the protocol.
            val slot = if (stack) innerWidth else cachedPreferredBadgeWidth
            val badgeW = RouteCardLayout.compactBadgeSlot(innerWidth, slot,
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
            val padding = RouteCardLayout.horizontalPadding(badgeW, cfg.badgePaddingH)
            val label = badgeText(state, badgeW, cfg)
            textPaint.textAlign = Paint.Align.RIGHT
            canvas.drawText(label, badgeRight - padding, baseline, textPaint)
            textPaint.textAlign = Paint.Align.LEFT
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
        if (state.isSelected || state.selectionPending) {
            val size = cfg.checkSize
            val top = titleTop + ((title.getLineBottom(0) - size) / 2f)
            paint.reset()
            paint.isAntiAlias = true
            paint.color = state.controls
            paint.strokeWidth = cfg.checkStroke
            paint.strokeCap = Paint.Cap.ROUND
            val checkLeft = innerRight - size
            if (state.isSelected) {
                canvas.drawLine(checkLeft + size * .14f, top + size * .5f,
                    checkLeft + size * .40f, top + size * .77f, paint)
                canvas.drawLine(checkLeft + size * .40f, top + size * .77f,
                    checkLeft + size * .90f, top + size * .23f, paint)
            } else {
                // A small, static clock gives feedback during a real pending
                // selector request without a perpetual decorative animator.
                paint.color = state.subtitleColor
                paint.style = Paint.Style.STROKE
                val x = checkLeft + size * .5f
                val y = top + size * .5f
                canvas.drawCircle(x, y, size * .40f, paint)
                canvas.drawLine(x, y, x, y - size * .22f, paint)
                canvas.drawLine(x, y, x + size * .16f, y, paint)
            }
        }

        // The badge reserves width only after the stock protocol label fits.
        // Longer custom subtitles ellipsize, with the full text in accessibility.
        val subtitleWidth = (innerWidth - reservedRight).coerceAtLeast(0f)
        textPaint.textSize = cfg.subtitleTextSize
        textPaint.color = state.subtitleColor
        textPaint.isFakeBoldText = false
        val subtitle = state.ellipsizedSubtitle(subtitleWidth, textPaint)
        // Align all first footer lines at the same baseline, even a group or
        // local action that has no latency badge.
        val subtitleTop = if (stack) footerTop else footerTop + (footerHeight - cachedSubHeight) / 2f
        canvas.drawText(subtitle, 0, subtitle.length, innerLeft, subtitleTop - cachedSubAscent, textPaint)
    }
}
