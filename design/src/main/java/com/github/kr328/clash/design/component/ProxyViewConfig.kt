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

    val selectedControl = Color.WHITE
    val selectedBackground = context.resolveThemedColor(com.google.android.material.R.attr.colorPrimary)

    val unselectedControl = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val unselectedSubtitleControl = context.resolveThemedColor(R.attr.colorTextSecondary)
    val unselectedBackground = colorCardBg

    val cardStrokeColor = context.resolveThemedColor(R.attr.colorCardStroke)
    val strokeWidth = (1f * density).coerceAtLeast(1f)

    val layoutPadding = context.getPixels(R.dimen.proxy_layout_padding).toFloat()
    val contentPadding
        get() = when (proxyLine) {
            1 -> (16f * density)
            2 -> context.getPixels(R.dimen.proxy_content_padding).toFloat()
            else -> context.getPixels(R.dimen.proxy_content_padding_grid3).toFloat()
        }
    val textMargin
        get() = when (proxyLine) {
            1 -> (6f * density)
            2 -> context.getPixels(R.dimen.proxy_text_margin).toFloat()
            else -> context.getPixels(R.dimen.proxy_text_margin_grid3).toFloat()
        }
    val textSize
        get() = when (proxyLine) {
            1 -> (14f * context.resources.displayMetrics.scaledDensity)
            2 -> context.getPixels(R.dimen.proxy_text_size).toFloat()
            else -> context.getPixels(R.dimen.proxy_text_size_grid3).toFloat()
        }
    val subtitleTextSize
        get() = when (proxyLine) {
            1 -> (12f * context.resources.displayMetrics.scaledDensity)
            2 -> (11f * context.resources.displayMetrics.scaledDensity)
            else -> (10f * context.resources.displayMetrics.scaledDensity)
        }
    val delayTextSize
        get() = (11f * context.resources.displayMetrics.scaledDensity)

    val cardRadius = context.getPixels(R.dimen.proxy_card_radius).toFloat()
    val badgePaddingH = (7f * density)
    val badgePaddingV = (3f * density)
    val badgeRadius = (999f * density)

    val delayFastColor = Color.parseColor("#10A37F")
    val delayMediumColor = Color.parseColor("#D97706")
    val delaySlowColor = Color.parseColor("#DC2626")
    val delayFastBg = Color.parseColor("#1A10A37F")
    val delayMediumBg = Color.parseColor("#1AF59E0B")
    val delaySlowBg = Color.parseColor("#1AE5484D")
    val delaySelectedTextColor = Color.WHITE
    val delaySelectedBg = Color.parseColor("#33FFFFFF")
}