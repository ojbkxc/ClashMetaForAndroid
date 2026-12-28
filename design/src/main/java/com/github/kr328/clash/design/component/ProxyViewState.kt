package com.github.kr328.clash.design.component

import android.graphics.Color
import android.text.TextPaint
import android.text.TextUtils
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.model.RouteLatencyLabel
import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.RouteNodePresentation
import kotlin.math.roundToInt

class ProxyViewState(
    val config: ProxyViewConfig,
    val proxy: Proxy,
    private val parent: ProxyState,
    private val link: ProxyState?,
    val selectable: Boolean,
) {
    var title: String = ""
    var subtitle: String = ""
    var delayText: String = ""
    var delayTextColor: Int = 0
    var delayBadgeBg: Int = 0
    var background: Int = config.unselectedBackground
    var controls: Int = config.unselectedControl
    var subtitleColor: Int = config.unselectedSubtitleControl

    private var cachedEllipsizedSubtitle: CharSequence = ""

    fun sharesLinkState(other: ProxyViewState): Boolean = link === other.link

    val isSelected: Boolean
        get() = proxy.name == parent.now

    val subscriptionHint = RouteNodePresentation.isSubscriptionHint(proxy.name, proxy.isGroup)
    private val presentationSubtitle = if (subscriptionHint)
        config.context.getString(R.string.route_subscription_hint) + " · " + proxy.subtitle else proxy.subtitle
    private val groupLabel = if (proxy.isGroup) when (proxy.type.lowercase(java.util.Locale.ROOT)) {
        "urltest" -> config.context.getString(R.string.route_group_auto)
        "fallback" -> config.context.getString(R.string.route_group_fallback)
        "loadbalance", "load-balance" -> config.context.getString(R.string.route_group_balance)
        "selector" -> config.context.getString(R.string.route_group_manual)
        else -> proxy.type
    } else ""
    private var delayInitialized = false
    val latency = RouteLatencyLabel.from(proxy.isGroup, proxy.nodeDelay, proxy.nodeDelayKind, proxy.nodeTestState, proxy.type)
    val displayLatency = RouteDisplayLatency.from(latency, proxy.nodeDelay, proxy.nodeFreshForMs, proxy.delay, proxy.routeFreshForMs, proxy.routeTestFailed)
    private var selected: Boolean = false
    private var parentNow: String = ""
    private var linkNow: String? = null

    private var cachedSubtitleSrc: String? = null
    private var cachedMaxWidth: Float = -1f
    private var cachedSubtitleSize: Float = -1f

    private var lastFrameTime = android.os.SystemClock.uptimeMillis()
    private var animStartBg = config.unselectedBackground
    private var animTargetBg = config.unselectedBackground
    private var animElapsedMs = ANIM_DURATION_MS

    fun ellipsizedSubtitle(maxWidth: Float, textPaint: TextPaint): CharSequence {
        if (cachedMaxWidth != maxWidth || cachedSubtitleSrc != subtitle || cachedSubtitleSize != textPaint.textSize) {
            cachedEllipsizedSubtitle = TextUtils.ellipsize(subtitle, textPaint, maxWidth, TextUtils.TruncateAt.END)
            cachedSubtitleSrc = subtitle
            cachedSubtitleSize = textPaint.textSize
            cachedMaxWidth = maxWidth
        }
        return cachedEllipsizedSubtitle
    }

    fun update(snap: Boolean): Boolean {
        val frameTime = android.os.SystemClock.uptimeMillis()
        var invalidate = false

        if (proxy.isGroup) {
            title = proxy.name

            if (link == null) {
                subtitle = groupLabel
            } else if (linkNow != link.now) {
                linkNow = link.now
                subtitle = if (link.now.isBlank()) groupLabel else "$groupLabel · ${link.now}"
            }
        } else {
            title = proxy.title.ifBlank { proxy.name }
            subtitle = presentationSubtitle
        }

        if (parentNow != parent.now) {
            parentNow = parent.now
            selected = proxy.name == parent.now
        }

        // The fallback is visibly marked as proxy latency; never render it as endpoint RTT.
        val hasDelay = displayLatency.directMs != null || displayLatency.proxyMs != null
        if (!delayInitialized) {
            delayInitialized = true
            delayText = displayLatency.proxyMs?.let { config.context.getString(R.string.route_proxy_latency_badge, it) }
                ?: if (displayLatency.proxyFailed) {
                    val failed = config.context.getString(R.string.route_proxy_failed_short)
                    displayLatency.directMs?.let { "${it}ms · $failed" } ?: failed
                }
                else when (displayLatency.direct) {
                RouteLatencyLabel.Hidden -> ""
                RouteLatencyLabel.Numeric -> "${proxy.nodeDelay}ms"
                RouteLatencyLabel.Pending -> config.context.getString(R.string.route_rtt_pending)
                RouteLatencyLabel.Failed -> config.context.getString(R.string.route_rtt_failed_short)
                RouteLatencyLabel.Unsupported -> config.context.getString(R.string.route_rtt_unsupported_short)
                RouteLatencyLabel.Unavailable -> config.context.getString(R.string.route_rtt_unavailable_short)
                RouteLatencyLabel.Unknown -> "—"
            }
        }

        controls = if (selected) config.selectedControl else config.unselectedControl
        subtitleColor = config.unselectedSubtitleControl
        delayTextColor = when {
            displayLatency.proxyFailed || (!hasDelay && displayLatency.direct == RouteLatencyLabel.Failed) -> config.delayFailureColor
            selected && hasDelay -> config.delaySelectedTextColor
            else -> config.unselectedSubtitleControl
        }
        delayBadgeBg = 0

        val target = if (selected) config.selectedBackground else config.unselectedBackground
        if (snap) {
            background = target
            animTargetBg = target
            animElapsedMs = ANIM_DURATION_MS
        } else {
            if (target != animTargetBg) {
                animStartBg = background
                animTargetBg = target
                animElapsedMs = 0L
            }
            if (background != animTargetBg) {
                val delta = (frameTime - lastFrameTime).coerceIn(0L, 64L)
                animElapsedMs = (animElapsedMs + delta).coerceAtMost(ANIM_DURATION_MS)
                val t = animElapsedMs.toFloat() / ANIM_DURATION_MS.toFloat()
                background = if (t >= 1f) {
                    animTargetBg
                } else {
                    interpolateColor(animStartBg, animTargetBg, t)
                }
                invalidate = true
            }
        }

        lastFrameTime = frameTime
        return invalidate
    }

    private fun interpolateColor(from: Int, to: Int, t: Float): Int {
        val a = (Color.alpha(from) + (Color.alpha(to) - Color.alpha(from)) * t).roundToInt()
        val r = (Color.red(from) + (Color.red(to) - Color.red(from)) * t).roundToInt()
        val g = (Color.green(from) + (Color.green(to) - Color.green(from)) * t).roundToInt()
        val b = (Color.blue(from) + (Color.blue(to) - Color.blue(from)) * t).roundToInt()
        return Color.argb(a, r, g, b)
    }

    companion object {
        private const val ANIM_DURATION_MS = 180L
    }
}
