package com.github.kr328.clash.design.component

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.widget.NestedScrollView
import androidx.core.widget.TextViewCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.limitReadableWidth
import kotlin.math.roundToInt

/** Simple, single-tap options; only the existing confirmed/saved index gets a check. */
internal fun showProxyChoiceSheet(
    context: Context, title: Int, labels: List<String>, selected: Int, onChoose: (Int) -> Unit,
) {
    val dialog = AppBottomSheetDialog(context)
    val density = context.resources.displayMetrics.density
    fun dp(value: Int) = (value * density).roundToInt()
    val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val body = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        setPaddingRelative(dp(16), dp(4), dp(16), dp(16))
        addView(TextView(context).apply {
            setText(title)
            textSize = 20f
            setTextColor(primary)
            setTypeface(Typeface.DEFAULT, Typeface.BOLD)
            setPaddingRelative(dp(6), dp(8), dp(6), dp(8))
            ViewCompat.setAccessibilityHeading(this, true)
        })
        for ((index, label) in labels.withIndex()) addView(TextView(context).apply {
            text = label
            textSize = 16f
            setTextColor(primary)
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(48)
            setPaddingRelative(dp(16), dp(8), dp(16), dp(8))
            isSelected = selected == index
            ViewCompat.setStateDescription(this, context.getString(
                if (isSelected) R.string.home_mode_selected else R.string.home_mode_not_selected
            ))
            if (isSelected) {
                setBackgroundResource(R.drawable.bg_proxy_soft_pill)
                setTypeface(Typeface.DEFAULT, Typeface.BOLD)
                setCompoundDrawablesRelativeWithIntrinsicBounds(0, 0, R.drawable.ic_proxy_chosen, 0)
                TextViewCompat.setCompoundDrawableTintList(this, ColorStateList.valueOf(primary))
                compoundDrawablePadding = dp(12)
            } else {
                val ripple = android.util.TypedValue()
                if (context.theme.resolveAttribute(android.R.attr.selectableItemBackground, ripple, true))
                    setBackgroundResource(ripple.resourceId)
            }
            isFocusable = true
            setOnClickListener {
                dialog.dismiss()
                onChoose(index)
            }
        })
    }
    body.limitReadableWidth()
    dialog.setContentView(NestedScrollView(context).apply { addView(body) })
    dialog.show()
}
