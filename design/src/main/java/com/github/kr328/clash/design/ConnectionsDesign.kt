package com.github.kr328.clash.design

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.SystemClock
import android.text.format.Formatter
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import com.github.kr328.clash.core.model.ActiveConnectionPageWire
import com.github.kr328.clash.design.databinding.DesignConnectionsBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.root
import kotlin.math.roundToInt

class ConnectionsDesign(context: Context) : Design<ConnectionsDesign.Request>(context) {
    enum class Request { Refresh, Previous, Next }
    private val binding = DesignConnectionsBinding.inflate(context.layoutInflater, context.root, false)
    override val root: View get() = binding.root
    private val unknown get() = context.getString(R.string.connection_details_unknown)
    private val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val cardBg = context.resolveThemedColor(R.attr.colorCardBackground)
    private val cardRadius = context.resources.getDimension(R.dimen.ui_card_radius)

    init {
        binding.self = this
        binding.activityBarLayout.applyFrom(context)
        binding.connectionControls.limitReadableWidth()
        binding.connectionRows.limitReadableWidth()
        binding.refresh.setOnClickListener { requests.trySend(Request.Refresh) }
        binding.previous.setOnClickListener { requests.trySend(Request.Previous) }
        binding.next.setOnClickListener { requests.trySend(Request.Next) }
    }

    private fun dp(value: Int) = (value * context.resources.displayMetrics.density).roundToInt()

    fun loading() {
        binding.connectionSummary.setText(R.string.connection_details_loading)
        binding.refresh.isEnabled = false
        binding.previous.isEnabled = false
        binding.next.isEnabled = false
        binding.connectionRows.removeAllViews()
    }

    fun clear(status: ActiveConnectionPageWire.Status = ActiveConnectionPageWire.Status.UNAVAILABLE) {
        binding.connectionRows.removeAllViews()
        binding.pagination.visibility = View.GONE
        binding.refresh.isEnabled = true
        binding.connectionSummary.setText(when (status) {
            ActiveConnectionPageWire.Status.UNSUPPORTED -> R.string.connection_details_feature_unsupported
            ActiveConnectionPageWire.Status.STALE -> R.string.connection_details_stale
            ActiveConnectionPageWire.Status.BUSY -> R.string.connection_details_busy
            ActiveConnectionPageWire.Status.LIMITED -> R.string.connection_details_limited
            ActiveConnectionPageWire.Status.ERROR -> R.string.connection_details_error
            else -> R.string.connection_details_idle
        })
    }

    fun show(page: ActiveConnectionPageWire, hasPrevious: Boolean) {
        if (page.status != ActiveConnectionPageWire.Status.AVAILABLE) {
            clear(page.status)
            return
        }
        binding.connectionRows.removeAllViews()
        binding.refresh.isEnabled = true
        binding.pagination.visibility = if (hasPrevious || page.nextOffset != null) View.VISIBLE else View.GONE
        binding.previous.isEnabled = hasPrevious
        binding.next.isEnabled = page.nextOffset != null
        val summary = if (page.rows.isEmpty()) context.getString(R.string.connection_details_empty)
        else context.getString(if (page.complete) R.string.connection_details_count else R.string.connection_details_partial,
            page.offset + 1, page.offset + page.rows.size, page.observedCount)
        val ageSeconds = (SystemClock.elapsedRealtimeNanos() - page.sampledAtNanos)
            .coerceAtLeast(0L) / 1_000_000_000L
        binding.connectionSummary.text = summary + "\n" +
            context.getString(R.string.connection_details_age, ageSeconds)
        // One bounded page (<=32 rows), no unbounded RecyclerView dataset/history.
        page.rows.forEach { binding.connectionRows.addView(card(it)) }
        binding.connectionScroll.scrollTo(0, 0)
    }

    private fun state(value: String?, field: ActiveConnectionPageWire.FieldState): String = value
        ?: if (field == ActiveConnectionPageWire.FieldState.UNSUPPORTED)
            context.getString(R.string.connection_details_unsupported) else unknown

    private fun card(row: ActiveConnectionPageWire.Row): View {
        val box = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(8) }
            background = GradientDrawable().apply {
                setColor(cardBg)
                cornerRadius = cardRadius
            }
            setPadding(dp(14), dp(12), dp(14), dp(12))
        }
        fun line(value: String, main: Boolean = false) {
            box.addView(TextView(context).apply {
                text = value
                textSize = if (main) 15f else 13f
                setTextColor(if (main) primary else secondary)
                if (main) typeface = Typeface.DEFAULT_BOLD
                setPadding(0, if (main) 0 else dp(4), 0, 0)
                setTextIsSelectable(false)
            }, LinearLayout.LayoutParams(-1, -2))
        }
        line(state(row.destination, row.destinationState), true)
        line(context.getString(R.string.connection_details_app, state(row.app, row.appState)))
        val rule = row.ruleType?.let { type -> row.rulePayload?.let { "$type · $it" } ?: type }
        line(context.getString(R.string.connection_details_rule, state(rule, row.ruleState)))
        val chain = row.chain.takeIf { it.isNotEmpty() }?.joinToString(" → ")
        line(context.getString(when (row.chainOrder) {
            "LEAF_FIRST" -> R.string.connection_details_chain_leaf
            "ROOT_FIRST" -> R.string.connection_details_chain_root
            else -> R.string.connection_details_chain_unknown
        }, state(chain, row.chainState)))
        fun bytes(value: Long?): String = value?.let { Formatter.formatShortFileSize(context, it) }
            ?: state(null, row.counterState)
        line(context.getString(R.string.connection_details_bytes, bytes(row.upload), bytes(row.download)))
        line(when (row.rateState) {
            ActiveConnectionPageWire.RateState.OBSERVED -> context.getString(R.string.connection_details_rate,
                row.uploadPerSecond?.let { Formatter.formatShortFileSize(context, it) } ?: unknown,
                row.downloadPerSecond?.let { Formatter.formatShortFileSize(context, it) } ?: unknown)
            ActiveConnectionPageWire.RateState.COUNTER_RESET -> context.getString(R.string.connection_details_rate_reset)
            ActiveConnectionPageWire.RateState.UNSUPPORTED -> context.getString(R.string.connection_details_rate_unsupported)
            else -> context.getString(R.string.connection_details_rate_unknown)
        })
        return box
    }
}
