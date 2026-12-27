package com.github.kr328.clash.design.view

import android.content.Context
import android.util.AttributeSet
import android.widget.ScrollView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LayoutGeometry

/** Keep the toolbar fixed and let extra controls scroll above the real node list. */
class ProxyControlsScrollView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
    defStyleAttr: Int = 0,
) : ScrollView(context, attrs, defStyleAttr) {
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val mode = MeasureSpec.getMode(heightMeasureSpec)
        val height = MeasureSpec.getSize(heightMeasureSpec)
        val bounded = if (mode == MeasureSpec.AT_MOST) {
            val reserve = resources.getDimensionPixelSize(R.dimen.proxy_list_min_visible)
            MeasureSpec.makeMeasureSpec(LayoutGeometry.proxyControlsLimit(height, reserve), MeasureSpec.AT_MOST)
        } else heightMeasureSpec
        super.onMeasure(widthMeasureSpec, bounded)
    }
}
