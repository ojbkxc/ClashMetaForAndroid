package com.github.kr328.clash.design.component

import android.content.Context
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
    val checkSize = 14f * density
    val checkGap = 4f * density
    val checkStroke = 1.8f * density

    val layoutPadding = context.getPixels(R.dimen.proxy_layout_padding).toFloat()
    private val scaled = context.resources.displayMetrics.scaledDensity
    private val paddingByColumn = floatArrayOf(16f * density,
        12f * density,
        context.getPixels(R.dimen.proxy_content_padding_grid3).toFloat())
    private val marginByColumn = floatArrayOf(6f * density,
        context.getPixels(R.dimen.proxy_text_margin).toFloat(),
        context.getPixels(R.dimen.proxy_text_margin_grid3).toFloat())
    private val titleByColumn = floatArrayOf(14f * scaled,
        context.getPixels(R.dimen.proxy_text_size).toFloat(),
        context.getPixels(R.dimen.proxy_text_size_grid3).toFloat())
    private val subtitleByColumn = floatArrayOf(12f * scaled, 11f * scaled, 10f * scaled)
    private val columnIndex get() = proxyLine.coerceIn(1, 3) - 1

    val contentPadding get() = if (columnIndex == 2) 8f * density else paddingByColumn[columnIndex]
    val verticalContentPadding get() = if (columnIndex == 2) 7f * density else 10f * density
    // Use more title space with larger text but reserve the same height on
    // every card; long names do not stretch just their individual grid rows.
    val titleRows = if (android.os.Build.VERSION.SDK_INT >= 23 &&
        context.resources.configuration.fontScale >= 1.3f) 2 else 1
    val textMargin get() = marginByColumn[columnIndex]
    val textSize get() = titleByColumn[columnIndex]
    val subtitleTextSize get() = subtitleByColumn[columnIndex]
    val delayTextSize get() = if (columnIndex == 2) 10.5f * scaled else 11f * scaled

    // Read the system preference as a real animation starts; never keep a
    // decorative animator running when the device disables animations.
    fun animationsEnabled(): Boolean = try {
        if (android.os.Build.VERSION.SDK_INT >= 26)
            android.animation.ValueAnimator.areAnimatorsEnabled()
        else android.provider.Settings.Global.getFloat(context.contentResolver,
            android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
    } catch (_: Exception) { true }

    val cardRadius = 18f * density
    val badgePaddingH = 2f * density
    val badgePaddingV = 1f * density
    val badgeRadius = (999f * density)

    // No arbitrary speed tiers imply a node is online. Only an actual failed probe gets an error color.
    val delaySelectedTextColor = selectedControl
    val delayFailureColor = context.resolveThemedColor(R.attr.colorStatusError)
}