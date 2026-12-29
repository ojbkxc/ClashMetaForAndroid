package com.github.kr328.clash.design.component

import android.graphics.Color
import android.text.TextPaint
import android.text.TextUtils
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.model.ProxyCardInteraction
import com.github.kr328.clash.design.model.RouteLatencyLabel
import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.RouteNodePresentation
import com.github.kr328.clash.design.model.RouteCardPresentation
import com.github.kr328.clash.design.model.RouteCardPresentation.BadgeKind
import kotlin.math.roundToInt

class ProxyViewState(
    val config: ProxyViewConfig,
    val proxy: Proxy,
    private val parent: ProxyState,
    private val link: ProxyState?,
    val selectable: Boolean,
    private val interaction: ProxyCardInteraction = ProxyCardInteraction(),
) {
    var title: String = ""
    var subtitle: String = ""
    var subtitleDescription: String = ""
    var delayText: String = ""
    var compactDelayText: String = ""
    private var measuredDelayText: String = ""
    private var measuredCompactText: String = ""
    var delayTextColor: Int = 0
    var delayBadgeBg: Int = 0
    var background: Int = config.unselectedBackground
    var controls: Int = config.unselectedControl
    var subtitleColor: Int = config.unselectedSubtitleControl

    private var cachedEllipsizedSubtitle: CharSequence = ""

    fun sharesLinkState(other: ProxyViewState): Boolean = link === other.link

    val isSelected: Boolean
        get() = proxy.name == parent.now

    val selectionPending: Boolean
        get() = interaction.selecting(proxy.name, isSelected, selectable)

    val testing: Boolean
        get() = interaction.testing(proxy.nodeTestId, latency != RouteLatencyLabel.Hidden)

    val subscriptionHint = RouteNodePresentation.isSubscriptionHint(proxy.name, proxy.isGroup)
    private val sourceSubtitle = if (subscriptionHint)
        config.context.getString(R.string.route_subscription_hint) + " · " + proxy.subtitle else proxy.subtitle
    private val presentationSubtitle = if (subscriptionHint) sourceSubtitle
        else RouteCardPresentation.protocolSubtitle(proxy.type, proxy.subtitle)
    val automaticGroup = proxy.isGroup && proxy.type.lowercase(java.util.Locale.ROOT) in
        setOf("urltest", "fallback", "loadbalance", "load-balance")
    private val groupLabel = if (proxy.isGroup) when (proxy.type.lowercase(java.util.Locale.ROOT)) {
        "urltest" -> config.context.getString(R.string.route_group_auto)
        "fallback" -> config.context.getString(R.string.route_group_fallback)
        "loadbalance", "load-balance" -> config.context.getString(R.string.route_group_balance)
        "selector" -> config.context.getString(R.string.route_group_manual)
        else -> proxy.type
    } else ""
    private var delayInitialized = false
    private var groupSubtitleInitialized = false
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

            val choice = link?.now.orEmpty()
            if (!groupSubtitleInitialized || linkNow != choice) {
                groupSubtitleInitialized = true
                linkNow = choice
                subtitle = if (choice.isBlank()) groupLabel
                    else config.context.getString(R.string.route_card_group_choice, choice)
                // The lightweight core readback confirms the immediate member.
                // For nested groups, do not invent a terminal leaf.
                subtitleDescription = if (choice.isBlank()) groupLabel
                    else config.context.getString(R.string.route_card_group_choice_description, groupLabel, choice)
            }
        } else {
            title = proxy.title.ifBlank { proxy.name }
            subtitle = presentationSubtitle
            subtitleDescription = sourceSubtitle.ifBlank { proxy.type }
        }

        if (parentNow != parent.now) {
            parentNow = parent.now
            selected = proxy.name == parent.now
        }

        // The fallback is visibly marked as proxy latency; never render it as endpoint RTT.
        val hasDelay = displayLatency.directMs != null || displayLatency.proxyMs != null
        if (!delayInitialized) {
            delayInitialized = true
            val badge = RouteCardPresentation.badge(displayLatency)
            measuredDelayText = when (badge.kind) {
                BadgeKind.Hidden -> ""
                BadgeKind.Unknown -> "—"
                BadgeKind.Pending -> config.context.getString(R.string.route_card_untested)
                BadgeKind.Unsupported -> config.context.getString(R.string.route_rtt_unsupported_short)
                BadgeKind.Unavailable -> config.context.getString(R.string.route_rtt_unavailable_short)
                BadgeKind.DirectMs -> config.context.getString(R.string.route_card_direct_ms, checkNotNull(badge.ms))
                BadgeKind.ProxyMs -> config.context.getString(R.string.route_card_proxy_ms, checkNotNull(badge.ms))
                BadgeKind.DirectFailed -> config.context.getString(R.string.route_rtt_failed_short)
                BadgeKind.WebsiteFailed -> config.context.getString(R.string.route_card_website_failed)
                BadgeKind.DirectMsWithWebsiteFailure -> config.context.getString(
                    R.string.route_card_direct_and_website_failed, checkNotNull(badge.ms))
            }
            measuredCompactText = when (badge.kind) {
                BadgeKind.ProxyMs -> config.context.getString(R.string.route_card_proxy_ms_compact, checkNotNull(badge.ms))
                BadgeKind.DirectMsWithWebsiteFailure -> config.context.getString(
                    R.string.route_card_direct_and_website_failed_compact, checkNotNull(badge.ms))
                else -> measuredDelayText
            }
        }
        // Only an identified single-node test request owns this transient
        // receipt. The core's ordinary Pending status means "not tested",
        // not that the node is currently running a test.
        delayText = if (testing) config.context.getString(R.string.route_card_testing) else measuredDelayText
        compactDelayText = if (testing) delayText else measuredCompactText

        controls = if (selected) config.selectedControl else config.unselectedControl
        subtitleColor = config.unselectedSubtitleControl
        delayTextColor = when {
            testing -> config.unselectedSubtitleControl
            displayLatency.proxyFailed || (!hasDelay && displayLatency.direct == RouteLatencyLabel.Failed) -> config.delayFailureColor
            selected && hasDelay -> config.delaySelectedTextColor
            else -> config.unselectedSubtitleControl
        }
        delayBadgeBg = 0

        val target = if (selected) config.selectedBackground else config.unselectedBackground
        if (snap || (target != animTargetBg && !config.animationsEnabled())) {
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
