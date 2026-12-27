package com.github.kr328.clash.design.component

import android.graphics.Color
import android.text.TextPaint
import android.text.TextUtils
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.design.model.ProxyState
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

    var cachedEllipsizedTitle: CharSequence = ""
        private set
    var cachedEllipsizedSubtitle: CharSequence = ""
        private set

    val isSelected: Boolean
        get() = proxy.name == parent.now

    private var delay: Int = Int.MIN_VALUE
    private var selected: Boolean = false
    private var parentNow: String = ""
    private var linkNow: String? = null

    private var cachedTitleSrc: String? = null
    private var cachedSubtitleSrc: String? = null
    private var cachedMaxWidth: Float = -1f
    private var cachedTitleSize: Float = -1f
    private var cachedSubtitleSize: Float = -1f
    private var cachedTitleBold: Boolean = false

    private var lastFrameTime = android.os.SystemClock.uptimeMillis()
    private var animStartBg = config.unselectedBackground
    private var animTargetBg = config.unselectedBackground
    private var animElapsedMs = ANIM_DURATION_MS

    fun ensureEllipsized(
        maxWidth: Float,
        textPaint: TextPaint,
        titleSize: Float,
        titleBold: Boolean,
        subtitleSize: Float,
    ) {
        if (cachedMaxWidth != maxWidth ||
            cachedTitleSrc !== title ||
            cachedTitleSize != titleSize ||
            cachedTitleBold != titleBold
        ) {
            textPaint.textSize = titleSize
            textPaint.isFakeBoldText = titleBold
            cachedEllipsizedTitle = TextUtils.ellipsize(
                title,
                textPaint,
                maxWidth,
                TextUtils.TruncateAt.END
            )
            textPaint.isFakeBoldText = false
            cachedTitleSrc = title
            cachedTitleSize = titleSize
            cachedTitleBold = titleBold
        }

        if (cachedMaxWidth != maxWidth ||
            cachedSubtitleSrc !== subtitle ||
            cachedSubtitleSize != subtitleSize
        ) {
            textPaint.textSize = subtitleSize
            textPaint.isFakeBoldText = false
            cachedEllipsizedSubtitle = TextUtils.ellipsize(
                subtitle,
                textPaint,
                maxWidth,
                TextUtils.TruncateAt.END
            )
            cachedSubtitleSrc = subtitle
            cachedSubtitleSize = subtitleSize
        }

        cachedMaxWidth = maxWidth
    }

    fun update(snap: Boolean): Boolean {
        val frameTime = android.os.SystemClock.uptimeMillis()
        var invalidate = false

        if (proxy.isGroup) {
            title = proxy.name

            if (link == null) {
                subtitle = proxy.type
            } else if (linkNow != link.now) {
                linkNow = link.now
                subtitle = "${proxy.type} · ${link.now.ifEmpty { "*" }}"
            }
        } else {
            title = proxy.title
            subtitle = proxy.subtitle
        }

        if (parentNow != parent.now) {
            parentNow = parent.now
            selected = proxy.name == parent.now
        }

        // Only the direct endpoint measurement belongs in this badge.
        // The URL-test estimate is retained for Mihomo route health, not used as a fallback.
        val hasDelay = proxy.nodeDelay in 1 until 0xffff && !proxy.isGroup &&
            (proxy.nodeDelayKind == "tcp" || proxy.nodeDelayKind == "quic")
        if (delay != proxy.nodeDelay) {
            delay = proxy.nodeDelay
            delayText = if (proxy.isGroup) "" else if (hasDelay) "${proxy.nodeDelay}ms" else "—"
        }

        if (selected) {
            controls = config.selectedControl
            subtitleColor = (controls and 0x00FFFFFF) or 0xCC000000.toInt()
            delayTextColor = config.delaySelectedTextColor
            delayBadgeBg = config.delaySelectedBg
        } else {
            controls = config.unselectedControl
            subtitleColor = config.unselectedSubtitleControl
            when {
                !hasDelay -> {
                    delayTextColor = config.unselectedSubtitleControl
                    delayBadgeBg = 0
                }
                proxy.nodeDelay < 200 -> {
                    delayTextColor = config.delayFastColor
                    delayBadgeBg = config.delayFastBg
                }
                proxy.nodeDelay < 500 -> {
                    delayTextColor = config.delayMediumColor
                    delayBadgeBg = config.delayMediumBg
                }
                else -> {
                    delayTextColor = config.delaySlowColor
                    delayBadgeBg = config.delaySlowBg
                }
            }
        }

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