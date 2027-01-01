package com.github.kr328.clash.design

import android.content.Context
import android.os.SystemClock
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import com.github.kr328.clash.core.model.ActiveConnectionPageWire
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.design.model.HomeConnectionSlice
import com.github.kr328.clash.design.model.HomeTrafficRankingDisplay
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlin.math.roundToInt

/** Embedded in the home ranking card. Only visible rows have views. */
class ConnectionsDesign internal constructor(
    private val context: Context,
    private val summary: TextView,
    private val refresh: View,
    private val rows: LinearLayout,
    private val createRow: (ActiveConnectionPageWire.Row, Int) -> View,
) {
    enum class Request { Refresh, Previous, Next, Close }
    var onRequest: (Request) -> Unit = {}
    private var page: ActiveConnectionPageWire? = null
    private var slice = HomeConnectionSlice(0, false)
    private var hasEarlierPage = false
    private val unknown get() = context.getString(R.string.connection_details_unknown)
    private val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)

    private fun button(label: Int, forward: Boolean) = TextView(context).apply {
        setText(label)
        textSize = 13f
        setTextColor(primary)
        gravity = Gravity.CENTER
        minimumHeight = (48 * resources.displayMetrics.density).roundToInt()
        isFocusable = true
        setBackgroundResource(R.drawable.bg_home_card_press)
        setOnClickListener { move(forward) }
    }

    private val previous = button(R.string.connection_details_previous, false)
    private val next = button(R.string.connection_details_next, true)
    internal val pager = LinearLayout(context).apply {
        visibility = View.GONE
        addView(previous, LinearLayout.LayoutParams(0, -2, 1f))
        addView(next, LinearLayout.LayoutParams(0, -2, 1f))
    }

    private fun move(forward: Boolean) {
        val current = page ?: return
        if (slice.move(forward)) render(current)
        else onRequest(if (forward) Request.Next else Request.Previous)
    }

    private fun reset(message: Int, enabled: Boolean) {
        page = null
        rows.removeAllViews()
        pager.visibility = View.GONE
        summary.setText(message)
        refresh.isEnabled = enabled
        refresh.alpha = if (enabled) 1f else 0.36f
    }

    fun loading() = reset(R.string.connection_details_loading, false)

    fun clear(status: ActiveConnectionPageWire.Status) {
        reset(when (status) {
            ActiveConnectionPageWire.Status.UNSUPPORTED -> R.string.connection_details_feature_unsupported
            ActiveConnectionPageWire.Status.STALE -> R.string.connection_details_stale
            ActiveConnectionPageWire.Status.BUSY -> R.string.connection_details_busy
            ActiveConnectionPageWire.Status.LIMITED -> R.string.connection_details_limited
            ActiveConnectionPageWire.Status.ERROR -> R.string.connection_details_error
            else -> R.string.connection_details_idle
        }, true)
    }

    fun show(page: ActiveConnectionPageWire, hasPrevious: Boolean, fromEnd: Boolean) {
        if (page.status != ActiveConnectionPageWire.Status.AVAILABLE) return clear(page.status)
        this.page = page
        slice = HomeConnectionSlice(page.rows.size, fromEnd)
        hasEarlierPage = hasPrevious
        refresh.isEnabled = true
        refresh.alpha = 1f
        render(page)
    }

    private fun render(page: ActiveConnectionPageWire) {
        rows.removeAllViews()
        previous.isEnabled = hasEarlierPage || slice.hasPrevious
        next.isEnabled = page.nextOffset != null || slice.hasNext
        previous.alpha = if (previous.isEnabled) 1f else 0.36f
        next.alpha = if (next.isEnabled) 1f else 0.36f
        pager.visibility = if (previous.isEnabled || next.isEnabled) View.VISIBLE else View.GONE
        summary.text = if (page.rows.isEmpty()) context.getString(R.string.connection_details_empty)
        else context.getString(if (page.complete) R.string.connection_details_count else R.string.connection_details_partial,
            page.offset + slice.start + 1, page.offset + slice.end, page.observedCount)
        val visible = page.rows.subList(slice.start, slice.end)
        val largest = visible.maxByOrNull { (it.upload ?: 0L).toDouble() + (it.download ?: 0L) } ?: return
        for (row in visible) {
            val progress = HomeTrafficRankingDisplay.progress(row.upload ?: 0, row.download ?: 0,
                largest.upload ?: 0, largest.download ?: 0)
            rows.addView(createRow(row, progress), LinearLayout.LayoutParams(-1, -2))
        }
    }

    internal fun state(value: String?, field: ActiveConnectionPageWire.FieldState): String = value
        ?: if (field == ActiveConnectionPageWire.FieldState.UNSUPPORTED)
            context.getString(R.string.connection_details_unsupported) else unknown

    internal fun details(row: ActiveConnectionPageWire.Row): String = buildList {
        val rule = row.ruleType?.let { type -> row.rulePayload?.let { "$type · $it" } ?: type }
        add(context.getString(R.string.connection_details_rule, state(rule, row.ruleState)))
        val chain = row.chain.takeIf { it.isNotEmpty() }?.joinToString(" → ")
        add(context.getString(when (row.chainOrder) {
            "LEAF_FIRST" -> R.string.connection_details_chain_leaf
            "ROOT_FIRST" -> R.string.connection_details_chain_root
            else -> R.string.connection_details_chain_unknown
        }, state(chain, row.chainState)))
        add(when (row.rateState) {
            ActiveConnectionPageWire.RateState.OBSERVED -> context.getString(R.string.connection_details_rate,
                row.uploadPerSecond?.let { HomeAllowanceFormat.bytes(it) } ?: unknown,
                row.downloadPerSecond?.let { HomeAllowanceFormat.bytes(it) } ?: unknown)
            ActiveConnectionPageWire.RateState.COUNTER_RESET -> context.getString(R.string.connection_details_rate_reset)
            ActiveConnectionPageWire.RateState.UNSUPPORTED -> context.getString(R.string.connection_details_rate_unsupported)
            else -> context.getString(R.string.connection_details_rate_unknown)
        })
        page?.let {
            val age = (SystemClock.elapsedRealtimeNanos() - it.sampledAtNanos).coerceAtLeast(0L) / 1_000_000_000L
            add(context.getString(R.string.connection_details_age, age))
        }
        add(context.getString(R.string.connection_details_note))
    }.joinToString("\n")
}
