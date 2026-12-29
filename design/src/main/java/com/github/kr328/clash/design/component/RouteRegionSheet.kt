package com.github.kr328.clash.design.component

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.widget.NestedScrollView
import androidx.core.widget.TextViewCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.model.RegionSheetLayout
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlin.math.roundToInt

/** Counts are from the current loaded group, before applying the search. */
internal class RouteRegionSheet(
    private val context: Context,
    private val choose: (String) -> Unit,
) {
    data class Choice(val pattern: String, val label: String, val count: Int)
    private val dialog = AppBottomSheetDialog(context)
    private fun dp(value: Int) = (value * context.resources.displayMetrics.density).roundToInt()
    private val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val chosenBackground = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val chosenText = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val card = context.resolveThemedColor(R.attr.colorSubtlePill)
    private val grid = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private var choices: List<Choice> = emptyList()
    private var selection = ""
    private var currentColumns = 0

    init {
        val content = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPaddingRelative(dp(16), dp(4), dp(16), dp(16))
            addView(TextView(context).apply {
                setText(R.string.route_region_show_all)
                textSize = 22f
                setTextColor(primary)
                setTypeface(Typeface.DEFAULT, Typeface.BOLD)
                setPaddingRelative(dp(4), dp(8), dp(4), dp(12))
                ViewCompat.setAccessibilityHeading(this, true)
            })
            addView(grid, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT))
        }
        grid.addOnLayoutChangeListener { _, left, _, right, _, _, _, _, _ ->
            val density = context.resources.displayMetrics.density
            val next = RegionSheetLayout.columns((right - left) / density, context.resources.configuration.fontScale)
            if (next != currentColumns) {
                currentColumns = next
                renderGrid()
            }
        }
        dialog.setContentView(NestedScrollView(context).apply { addView(content) })
    }

    val isShowing: Boolean get() = dialog.isShowing
    fun dismiss() = dialog.dismiss()

    fun show(choices: List<Choice>, selected: String) {
        update(choices, selected)
        dialog.show()
    }

    fun update(next: List<Choice>, selected: String) {
        if (choices == next && selection == selected) return
        choices = next.toList()
        selection = selected
        renderGrid()
    }

    private fun renderGrid() {
        val columns = currentColumns.takeIf { it > 0 } ?: 2
        grid.removeAllViews()
        for (row in choices.chunked(columns)) {
            val line = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.TOP
            }
            for (column in 0 until columns) {
                val params = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f)
                    .apply { if (column > 0) marginStart = dp(8) }
                val choice = row.getOrNull(column)
                if (choice != null) line.addView(cell(choice), params)
                else line.addView(android.widget.Space(context), params)
            }
            grid.addView(line, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT).apply { bottomMargin = dp(8) })
        }
    }

    private fun cell(choice: Choice): LinearLayout {
        val selected = choice.pattern == selection
        val fg = if (selected) chosenText else primary
        val count = context.resources.getQuantityString(R.plurals.route_region_node_count, choice.count, choice.count)
        fun shape(color: Int) = GradientDrawable().apply {
            setColor(color)
            cornerRadius = dp(16).toFloat()
        }
        return LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(58)
            setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
            background = RippleDrawable(ColorStateList.valueOf((fg and 0x00ffffff) or 0x20000000),
                shape(if (selected) chosenBackground else card), shape(Color.WHITE))
            isSelected = selected
            isFocusable = true
            isClickable = true
            contentDescription = context.getString(R.string.route_region_filter_option, choice.label) + ", " + count
            ViewCompat.setStateDescription(this, context.getString(
                if (selected) R.string.home_mode_selected else R.string.home_mode_not_selected))
            addView(TextView(context).apply {
                text = choice.label
                textSize = 14f
                setTextColor(fg)
                setTypeface(Typeface.DEFAULT, if (selected) Typeface.BOLD else Typeface.NORMAL)
                if (selected) {
                    setCompoundDrawablesRelativeWithIntrinsicBounds(0, 0, R.drawable.ic_proxy_chosen, 0)
                    TextViewCompat.setCompoundDrawableTintList(this, ColorStateList.valueOf(fg))
                    compoundDrawablePadding = dp(4)
                }
                importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO
            })
            addView(TextView(context).apply {
                text = count
                textSize = 12f
                setTextColor(if (selected) chosenText else secondary)
                importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO
            })
            setOnClickListener {
                dialog.dismiss()
                choose(choice.pattern)
            }
        }
    }
}
