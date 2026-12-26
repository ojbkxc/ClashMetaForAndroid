package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Color
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.util.getPixels
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.resolveThemedResourceId

class ProxyViewConfig(val context: Context, var proxyLine: Int) {
    private val colorCardBg = context.resolveThemedColor(R.attr.colorCardBackground)
    private val density = context.resources.displayMetrics.density

    val clickableBackground =
        context.resolveThemedResourceId(android.R.attr.selectableItemBackground)

    val selectedControl = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    val selectedBackground = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)

    val unselectedControl = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val unselectedSubtitleControl = context.resolveThemedColor(R.attr.colorTextSecondary)
    val unselectedBackground = colorCardBg

    val cardStrokeColor = context.resolveThemedColor(R.attr.colorCardStroke)
    val strokeWidth = (1f * density).coerceAtLeast(1f)

    val layoutPadding = context.getPixels(R.dimen.proxy_layout_padding).toFloat()
    private val scaled = context.resources.displayMetrics.scaledDensity
    private val paddingByColumn = floatArrayOf(16f * density,
        context.getPixels(R.dimen.proxy_content_padding).toFloat(),
        context.getPixels(R.dimen.proxy_content_padding_grid3).toFloat())
    private val marginByColumn = floatArrayOf(6f * density,
        context.getPixels(R.dimen.proxy_text_margin).toFloat(),
        context.getPixels(R.dimen.proxy_text_margin_grid3).toFloat())
    private val titleByColumn = floatArrayOf(14f * scaled,
        context.getPixels(R.dimen.proxy_text_size).toFloat(),
        context.getPixels(R.dimen.proxy_text_size_grid3).toFloat())
    private val subtitleByColumn = floatArrayOf(12f * scaled, 11f * scaled, 10f * scaled)
    private val columnIndex get() = proxyLine.coerceIn(1, 3) - 1

    val contentPadding get() = paddingByColumn[columnIndex]
    val textMargin get() = marginByColumn[columnIndex]
    val textSize get() = titleByColumn[columnIndex]
    val subtitleTextSize get() = subtitleByColumn[columnIndex]
    val delayTextSize = 11f * scaled

    val cardRadius = context.getPixels(R.dimen.proxy_card_radius).toFloat()
    val badgePaddingH = (7f * density)
    val badgePaddingV = (3f * density)
    val badgeRadius = (999f * density)

    private val dark = Color.red(colorCardBg) < 128
    val delayFastColor = Color.parseColor(if (dark) "#64E3B5" else "#00674D")
    val delayMediumColor = Color.parseColor(if (dark) "#FFD078" else "#884600")
    val delaySlowColor = Color.parseColor(if (dark) "#FF9999" else "#A41E26")
    val delayFastBg = Color.parseColor("#1A10A37F")
    val delayMediumBg = Color.parseColor("#1AF59E0B")
    val delaySlowBg = Color.parseColor("#1AE5484D")
    val delaySelectedTextColor = selectedControl
    val delaySelectedBg = (selectedControl and 0x00FFFFFF) or 0x24000000
}