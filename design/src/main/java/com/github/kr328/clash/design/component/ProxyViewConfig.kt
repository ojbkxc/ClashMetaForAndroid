package com.github.kr328.clash.design.component

import android.content.Context
import android.util.TypedValue
import com.github.kr328.clash.design.model.RouteCardLayout
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.util.getPixels
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.resolveThemedResourceId

class ProxyViewConfig(val context: Context, var proxyLine: Int) {
    private val colorCardBg = context.resolveThemedColor(R.attr.colorCardBackground)
    private val density = context.resources.displayMetrics.density

    val clickableBackground =
        context.resolveThemedResourceId(android.R.attr.selectableItemBackground)

    val selectedControl = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val selectedBackground = context.resolveThemedColor(R.attr.colorSubtlePill)

    val unselectedControl = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val unselectedSubtitleControl = context.resolveThemedColor(R.attr.colorTextSecondary)
    val unselectedBackground = colorCardBg

    val minTouchHeight = kotlin.math.ceil(48f * density).toInt()
    val layoutPadding = context.getPixels(R.dimen.proxy_layout_padding).toFloat()
    private val metrics = context.resources.displayMetrics
    private val styles = Array(3) { RouteCardLayout.style(it + 1) }
    private val columnIndex get() = proxyLine.coerceIn(1, 3) - 1
    private val style get() = styles[columnIndex]
    // TypedValue also honors nonlinear SP scaling on supported Android releases.
    private fun sp(value: Float) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, value, metrics)
    private val titleByColumn = FloatArray(3) { sp(styles[it].titleSp) }
    private val subtitleByColumn = FloatArray(3) { sp(styles[it].protocolSp) }
    private val delayByColumn = FloatArray(3) { sp(styles[it].latencySp) }

    val checkSize get() = style.checkDp * density
    val checkGap get() = style.checkGapDp * density
    val checkStroke = 1.8f * density
    val contentPadding get() = style.horizontalDp * density
    val verticalContentPadding get() = style.verticalDp * density
    // Reserve every card's full title slot at larger system text sizes.
    val titleRows = RouteCardLayout.titleRows(context.resources.configuration.fontScale,
        android.os.Build.VERSION.SDK_INT >= 23)
    val textMargin get() = style.gapDp * density
    val textSize get() = titleByColumn[columnIndex]
    val subtitleTextSize get() = subtitleByColumn[columnIndex]
    val delayTextSize get() = delayByColumn[columnIndex]

    // Read the system preference as a real animation starts; never keep a
    // decorative animator running when the device disables animations.
    fun animationsEnabled(): Boolean = try {
        if (android.os.Build.VERSION.SDK_INT >= 26)
            android.animation.ValueAnimator.areAnimatorsEnabled()
        else android.provider.Settings.Global.getFloat(context.contentResolver,
            android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
    } catch (_: Exception) { true }

    val cardRadius get() = style.radiusDp * density
    val badgePaddingH = 2f * density
    val badgePaddingV = 1f * density
    val badgeRadius = (999f * density)

    // No arbitrary speed tiers imply a node is online. Only an actual failed probe gets an error color.
    val delaySelectedTextColor = selectedControl
    val delayFailureColor = context.resolveThemedColor(R.attr.colorStatusError)
}