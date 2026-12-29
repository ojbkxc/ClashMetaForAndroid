package com.github.kr328.clash.design.view

import android.content.Context
import android.util.AttributeSet
import android.view.View
import android.view.ViewGroup
import com.github.kr328.clash.design.model.HomeSummaryGeometry
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Two-child home summary. Measure the independent trailing value/actions first.
 * When they would crowd the title, put them on their own trailing-aligned row.
 * This preserves the actual child views and accessibility/click targets: no
 * reparenting after layout, no new duplicate controls, and no scaled-down text.
 */
class HomeAdaptiveSummaryRow @JvmOverloads constructor(
    context: Context, attrs: AttributeSet? = null, defStyleAttr: Int = 0,
) : ViewGroup(context, attrs, defStyleAttr) {

    var primaryTextWidthDp = 110f
        set(value) {
            if (field != value) {
                field = value
                requestLayout()
            }
        }
    var primaryChromeWidthDp = 0f
        set(value) {
            if (field != value) {
                field = value
                requestLayout()
            }
        }

    private var arrangement = HomeSummaryGeometry.Arrangement(false, 0, 0)
    private val density get() = resources.displayMetrics.density
    private fun dp(value: Float) = (value * density).roundToInt()
    private val inlineGap get() = dp(8f)
    private val stackGap get() = dp(2f)

    override fun generateDefaultLayoutParams() = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT)
    override fun generateLayoutParams(attrs: AttributeSet) = LayoutParams(context, attrs)
    override fun generateLayoutParams(p: LayoutParams) = LayoutParams(p)
    override fun checkLayoutParams(p: LayoutParams) = true

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        if (childCount != 2) {
            // The XML contract is two children; remain safe during inflation.
            setMeasuredDimension(resolveSize(suggestedMinimumWidth, widthMeasureSpec),
                resolveSize(suggestedMinimumHeight, heightMeasureSpec))
            return
        }
        val primary = getChildAt(0)
        val trailing = getChildAt(1)
        val horizontalPadding = paddingLeft + paddingRight
        val verticalPadding = paddingTop + paddingBottom
        val naturalHeight = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
        val widthBounded = MeasureSpec.getMode(widthMeasureSpec) != MeasureSpec.UNSPECIFIED
        val widthLimit = (MeasureSpec.getSize(widthMeasureSpec) - horizontalPadding).coerceAtLeast(0)
        if (trailing.visibility != View.GONE) {
            val tailWidthSpec = if (widthBounded) MeasureSpec.makeMeasureSpec(widthLimit, MeasureSpec.AT_MOST)
                else MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
            trailing.measure(tailWidthSpec, naturalHeight)
        }
        val trailingWidth = if (trailing.visibility == View.GONE) 0 else trailing.measuredWidth
        val minimum = dp(primaryChromeWidthDp + primaryTextWidthDp * resources.configuration.fontScale)
        val available = if (widthBounded) widthLimit else max(suggestedMinimumWidth - horizontalPadding,
            minimum + trailingWidth + if (trailingWidth > 0) inlineGap else 0)
        arrangement = HomeSummaryGeometry.arrange(available, trailingWidth, minimum, inlineGap)
        primary.measure(MeasureSpec.makeMeasureSpec(arrangement.primaryWidth, MeasureSpec.EXACTLY), naturalHeight)
        val primaryHeight = if (primary.visibility == View.GONE) 0 else primary.measuredHeight
        val trailingHeight = if (trailing.visibility == View.GONE) 0 else trailing.measuredHeight
        val contentHeight = if (arrangement.stacked)
            primaryHeight + trailingHeight + stackGap
        else max(primaryHeight, trailingHeight)
        val childState = combineMeasuredStates(primary.measuredState,
            if (trailing.visibility == View.GONE) 0 else trailing.measuredState)
        setMeasuredDimension(
            resolveSizeAndState(max(suggestedMinimumWidth, horizontalPadding + available), widthMeasureSpec, childState),
            resolveSizeAndState(max(suggestedMinimumHeight, verticalPadding + contentHeight), heightMeasureSpec,
                childState shl MEASURED_HEIGHT_STATE_SHIFT),
        )
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        if (childCount != 2) return
        val primary = getChildAt(0)
        val trailing = getChildAt(1)
        val rtl = layoutDirection == View.LAYOUT_DIRECTION_RTL
        val contentHeight = (height - paddingTop - paddingBottom).coerceAtLeast(0)
        val available = (width - paddingLeft - paddingRight).coerceAtLeast(0)
        fun place(child: View, start: Int, y: Int) {
            if (child.visibility == View.GONE) return
            val x = if (rtl) width - paddingRight - start - child.measuredWidth else paddingLeft + start
            child.layout(x, y, x + child.measuredWidth, y + child.measuredHeight)
        }
        if (arrangement.stacked) {
            place(primary, 0, paddingTop)
            place(trailing, (available - trailing.measuredWidth).coerceAtLeast(0),
                paddingTop + primary.measuredHeight + stackGap)
        } else {
            place(primary, 0, paddingTop + (contentHeight - primary.measuredHeight).coerceAtLeast(0) / 2)
            place(trailing, arrangement.primaryWidth + arrangement.inlineGap,
                paddingTop + (contentHeight - trailing.measuredHeight).coerceAtLeast(0) / 2)
        }
    }
}
