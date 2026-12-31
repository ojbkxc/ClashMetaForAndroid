package com.github.kr328.clash.design.view

import android.content.Context
import android.util.AttributeSet
import android.view.View
import android.view.ViewGroup
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Places the single-line node name and its inline IP pill tightly together on
 * one row, with an optional plan line underneath. Supports RTL cleanly without
 * pushing the IP pill to the far trailing edge or wrapping onto a second line.
 */
class HomeNodeHeadlineLayout @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
    defStyleAttr: Int = 0,
) : ViewGroup(context, attrs, defStyleAttr) {

    var availableTitleWidthPx: Int = 0
        private set

    private val density get() = resources.displayMetrics.density
    private fun dp(value: Float) = (value * density).roundToInt()

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        if (childCount != 3) {
            setMeasuredDimension(
                resolveSize(suggestedMinimumWidth, widthMeasureSpec),
                resolveSize(suggestedMinimumHeight, heightMeasureSpec),
            )
            return
        }
        val title = getChildAt(0)
        val ip = getChildAt(1)
        val plan = getChildAt(2)
        val horizontalPadding = paddingLeft + paddingRight
        val verticalPadding = paddingTop + paddingBottom
        val bounded = MeasureSpec.getMode(widthMeasureSpec) != MeasureSpec.UNSPECIFIED
        val available = (MeasureSpec.getSize(widthMeasureSpec) - horizontalPadding).coerceAtLeast(0)
        val gap = dp(6f)
        val minTitle = dp(56f)
        val maxIp = dp(144f)
        val naturalHeight = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)

        val ipVisible = ip.visibility != View.GONE
        if (ipVisible) {
            val ipMax = if (bounded) {
                (available - minTitle - gap).coerceAtLeast(0).coerceAtMost(maxIp)
            } else {
                maxIp
            }
            ip.measure(MeasureSpec.makeMeasureSpec(ipMax, MeasureSpec.AT_MOST), naturalHeight)
        }
        val ipW = if (ipVisible) ip.measuredWidth else 0
        val ipH = if (ipVisible) ip.measuredHeight else 0

        val titleMax = if (bounded) {
            (available - if (ipW > 0) ipW + gap else 0).coerceAtLeast(0)
        } else {
            0
        }
        availableTitleWidthPx = titleMax
        val titleWidthSpec = if (bounded) {
            MeasureSpec.makeMeasureSpec(titleMax, MeasureSpec.AT_MOST)
        } else {
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
        }
        title.measure(titleWidthSpec, naturalHeight)
        val titleW = if (title.visibility == View.GONE) 0 else title.measuredWidth
        val titleH = if (title.visibility == View.GONE) 0 else title.measuredHeight

        val firstRowHeight = max(titleH, ipH)
        val planVisible = plan.visibility != View.GONE
        if (planVisible) {
            val planWidthSpec = if (bounded) {
                MeasureSpec.makeMeasureSpec(available, MeasureSpec.AT_MOST)
            } else {
                MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
            }
            plan.measure(planWidthSpec, naturalHeight)
        }
        val planW = if (planVisible) plan.measuredWidth else 0
        val planH = if (planVisible) plan.measuredHeight else 0

        val contentWidth = if (bounded) {
            available
        } else {
            max(titleW + if (ipW > 0) gap + ipW else 0, planW)
        }
        val contentHeight = firstRowHeight + if (planVisible) planH + dp(2f) else 0
        val childState = combineMeasuredStates(
            combineMeasuredStates(
                title.measuredState,
                if (ipVisible) ip.measuredState else 0,
            ),
            if (planVisible) plan.measuredState else 0,
        )
        setMeasuredDimension(
            resolveSizeAndState(
                max(suggestedMinimumWidth, horizontalPadding + contentWidth),
                widthMeasureSpec,
                childState,
            ),
            resolveSizeAndState(
                max(suggestedMinimumHeight, verticalPadding + contentHeight),
                heightMeasureSpec,
                childState shl MEASURED_HEIGHT_STATE_SHIFT,
            ),
        )
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        if (childCount != 3) return
        val title = getChildAt(0)
        val ip = getChildAt(1)
        val plan = getChildAt(2)
        val rtl = layoutDirection == View.LAYOUT_DIRECTION_RTL
        val gap = dp(6f)
        val titleH = if (title.visibility == View.GONE) 0 else title.measuredHeight
        val ipH = if (ip.visibility == View.GONE) 0 else ip.measuredHeight
        val firstRowHeight = max(titleH, ipH)

        fun place(child: View, start: Int, y: Int) {
            if (child.visibility == View.GONE) return
            val x = if (rtl) width - paddingRight - start - child.measuredWidth else paddingLeft + start
            child.layout(x, y, x + child.measuredWidth, y + child.measuredHeight)
        }

        place(title, 0, paddingTop + (firstRowHeight - titleH).coerceAtLeast(0) / 2)
        val ipStart = if (title.visibility == View.GONE) 0 else title.measuredWidth + gap
        place(ip, ipStart, paddingTop + (firstRowHeight - ipH).coerceAtLeast(0) / 2)
        if (plan.visibility != View.GONE) {
            place(plan, 0, paddingTop + firstRowHeight + dp(2f))
        }
    }
}
