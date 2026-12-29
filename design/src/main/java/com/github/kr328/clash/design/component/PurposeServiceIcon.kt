package com.github.kr328.clash.design.component

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.drawable.GradientDrawable
import android.view.View
import androidx.appcompat.widget.AppCompatImageView
import androidx.core.content.ContextCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.PurposeIconCatalog
import com.github.kr328.clash.design.model.PurposeIconCatalog.Style
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlin.math.roundToInt

/** Non-interactive decoration. The enclosing row owns touch and TalkBack. */
internal class PurposeServiceIcon(context: Context) : AppCompatImageView(context) {
    private val density = resources.displayMetrics.density
    private val surface = context.resolveThemedColor(R.attr.colorSubtlePill)
    private val lightPlate = ContextCompat.getColor(context, R.color.color_light_subtle_pill)
    private val ink = ColorStateList.valueOf(
        context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    )
    private val plate = GradientDrawable().apply { cornerRadius = 8 * density }
    private var bound: PurposeIconCatalog.Artwork? = null

    init {
        background = plate
        clipToOutline = true
        scaleType = ScaleType.FIT_CENTER
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        isClickable = false
        isFocusable = false
    }

    fun bind(purpose: LocalPurposeKind?, routeId: String) {
        val artwork = PurposeIconCatalog.resolve(purpose, routeId)
        if (artwork === bound) return
        val insetDp = when (artwork.style) {
            Style.Mono -> 5
            Style.Logo -> 4
            Style.Tile -> 0
        }
        val inset = (insetDp * density).roundToInt()
        plate.setColor(if (artwork.style == Style.Logo) lightPlate else surface)
        setPadding(inset, inset, inset, inset)
        setImageResource(artwork.drawable)
        // A recycled monochrome icon must not tint the next full-color logo.
        imageTintList = if (artwork.style == Style.Mono) ink else null
        bound = artwork
    }
}
