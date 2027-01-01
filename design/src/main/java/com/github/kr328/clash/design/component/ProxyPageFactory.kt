package com.github.kr328.clash.design.component

import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import androidx.recyclerview.widget.GridLayoutManager
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.design.model.RouteGrid
import com.github.kr328.clash.design.view.VerticalScrollableHost

class ProxyPageFactory(private val config: ProxyViewConfig, private val changeColumns: (Int) -> Unit) {
    class Holder(
        val recyclerView: RecyclerView,
        val root: View,
    ) : RecyclerView.ViewHolder(root)

    private val childrenPool = RecyclerView.RecycledViewPool()

    fun newInstance(): Holder {
        val root = VerticalScrollableHost(config.context).apply {
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }

        val recyclerView = RecyclerView(config.context).apply {
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }

        root.addView(recyclerView)

        recyclerView.apply {
            layoutManager = GridLayoutManager(config.context, 6).apply grid@ {
                spanSizeLookup = object : GridLayoutManager.SpanSizeLookup() {
                    override fun getSpanSize(position: Int): Int {
                        val metrics = recyclerView.resources.displayMetrics
                        val width = (this@grid.width - recyclerView.paddingLeft - recyclerView.paddingRight)
                            .coerceAtLeast(0) / metrics.density
                        return 6 / RouteGrid.columns(config.proxyLine, width,
                            recyclerView.resources.configuration.fontScale)
                    }
                }
            }

            // RecyclerView's first measurement can precede its first nonzero width. Reflow
            // one time on a real width change so a persisted three-column choice is restored.
            addOnLayoutChangeListener { view, left, _, right, _, oldLeft, _, oldRight, _ ->
                if (right - left != oldRight - oldLeft) view.post { view.requestLayout() }
            }

            // Do not steal one-finger taps, scrolling, long-press retests or pager swipes.
            addOnItemTouchListener(object : RecyclerView.SimpleOnItemTouchListener() {
                private val gesture = RouteGrid.PinchGesture()
                private fun span(e: MotionEvent) = kotlin.math.hypot(
                    e.getX(1) - e.getX(0), e.getY(1) - e.getY(0)
                )
                override fun onInterceptTouchEvent(rv: RecyclerView, e: MotionEvent): Boolean {
                    if (e.actionMasked != MotionEvent.ACTION_POINTER_DOWN || e.pointerCount != 2) return false
                    gesture.begin(span(e))
                    rv.parent?.requestDisallowInterceptTouchEvent(true)
                    return true
                }
                override fun onTouchEvent(rv: RecyclerView, e: MotionEvent) {
                    if (e.actionMasked == MotionEvent.ACTION_MOVE && e.pointerCount == 2) {
                        gesture.move(span(e))?.let(changeColumns)
                    }
                    if (e.actionMasked == MotionEvent.ACTION_POINTER_UP || e.pointerCount > 2) gesture.end()
                    if (e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) {
                        gesture.end()
                        rv.parent?.requestDisallowInterceptTouchEvent(false)
                    }
                }
            })
            // Avoid old/new cross-fades for every test receipt. Explicit
            // reordering (for example latency sort) remains visible but brief.
            if (!config.animationsEnabled()) itemAnimator = null
            else {
                (itemAnimator as? androidx.recyclerview.widget.SimpleItemAnimator)?.supportsChangeAnimations = false
                itemAnimator?.apply {
                    addDuration = 180L
                    removeDuration = 180L
                    moveDuration = 180L
                    changeDuration = 180L
                }
            }
            setRecycledViewPool(childrenPool)

            // Keep the top viewport inset clear even during scrolling and item moves.
            clipToPadding = true
        }

        return Holder(recyclerView, root).apply {
            root.tag = this
        }
    }

    fun fromRoot(root: View): Holder {
        return root.tag!! as Holder
    }
}