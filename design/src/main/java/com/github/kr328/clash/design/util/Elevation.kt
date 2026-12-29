package com.github.kr328.clash.design.util

import android.animation.ValueAnimator
import android.os.Build
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.view.ActivityBarLayout
import com.github.kr328.clash.design.view.ObservableScrollView

private class AppBarElevationController(
    private val activityBar: ActivityBarLayout
) {
    private var animator: ValueAnimator? = null

    var elevated: Boolean = false
        set(value) {
            if (field == value)
                return

            field = value

            // Flat toolbars do not need to allocate no-op animations on scroll.
            animator?.cancel()
            animator = null
            val target = if (value)
                activityBar.context.getPixels(R.dimen.toolbar_elevation).toFloat()
            else 0f
            if (activityBar.elevation == target) return
            val enabled = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O)
                ValueAnimator.areAnimatorsEnabled()
            else true // ValueAnimator itself obeys the platform scale on older Android versions.
            if (!enabled) {
                activityBar.elevation = target
                return
            }
            animator = ValueAnimator.ofFloat(activityBar.elevation, target).apply {
                duration = activityBar.resources.getInteger(R.integer.ui_motion_duration_short).toLong()
                addUpdateListener {
                    activityBar.elevation = it.animatedValue as Float
                }
                start()
            }
        }
}

fun RecyclerView.bindAppBarElevation(activityBar: ActivityBarLayout) {
    addOnScrollListener(object : RecyclerView.OnScrollListener() {
        private val controller = AppBarElevationController(activityBar)

        override fun onScrolled(recyclerView: RecyclerView, dx: Int, dy: Int) {
            controller.elevated = !recyclerView.isTop
        }
    })
}

fun ObservableScrollView.bindAppBarElevation(activityBar: ActivityBarLayout) {
    val controller = AppBarElevationController(activityBar)

    addOnScrollChangedListener { view, _, _, _, _ ->
        controller.elevated = !view.isTop
    }
}