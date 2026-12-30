package com.github.kr328.clash.design.view

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.util.AttributeSet
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.design.model.HomeTrafficRankingDisplay
import kotlin.math.roundToInt

/** Active-connection observations only. No ledger, no persistent storage and no per-row network reads. */
class HomeTrafficRankingCard @JvmOverloads constructor(
    context: Context, attrs: AttributeSet? = null,
) : LinearLayout(context, attrs) {
    enum class Group { Apps, Websites, Nodes }

    private val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val muted = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val selectedBg = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val selectedText = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val idleBg = context.resolveThemedColor(R.attr.colorSubtlePill)
    private var group = Group.Apps
    private var expanded = false
    private var snapshot: ActiveTrafficRanking? = null

    private val tabs: List<TextView>
    private val scope = text(12f, muted)
    private val hint = text(12f, muted)
    private val list = LinearLayout(context).apply { orientation = VERTICAL }
    private val more = text(13f, primary, medium = true)
    private val rows = mutableListOf<Row>()
    private var previousTabState: Pair<Group, Boolean>? = null

    init {
        visibility = GONE
        orientation = VERTICAL
        setBackgroundResource(R.drawable.bg_home_dashboard_card)
        setPadding(dp(12), dp(12), dp(12), dp(6))
        addView(text(16f, primary, medium = true).apply {
            setText(R.string.home_rank_title)
            androidx.core.view.ViewCompat.setAccessibilityHeading(this, true)
        })
        addView(scope, spaced(4))
        val selector = LinearLayout(context).apply { orientation = HORIZONTAL }
        tabs = listOf(R.string.home_rank_apps, R.string.home_rank_websites, R.string.home_rank_nodes)
            .mapIndexed { index, label ->
                text(13f, primary, medium = true).apply {
                    setText(label)
                    gravity = Gravity.CENTER
                    minHeight = dp(48)
                    setPadding(dp(3), dp(5), dp(3), dp(5))
                    isFocusable = true
                    isClickable = true
                    selector.addView(this, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f).apply {
                        if (index > 0) marginStart = dp(4)
                    })
                    setOnClickListener {
                        group = Group.values()[index]
                        expanded = false
                        render()
                    }
                }
            }
        addView(selector, spaced(6))
        addView(hint, spaced(6))
        addView(list)
        more.apply {
            gravity = Gravity.CENTER
            minHeight = dp(48)
            isFocusable = true
            isClickable = true
            setBackgroundResource(R.drawable.bg_home_card_press)
            setOnClickListener { expanded = !expanded; render() }
        }
        addView(more)
        render()
    }

    fun clear() {
        if (snapshot == null && visibility == GONE) return
        visibility = GONE
        snapshot = null
        expanded = false
        render()
    }

    fun show(snapshot: ActiveTrafficRanking?) {
        val observed = HomeTrafficRankingDisplay.visibleSnapshot(snapshot) ?: return clear()
        if (this.snapshot == observed) return
        if (this.snapshot == null && ranked(observed, group).isEmpty()) {
            // A newly shown card should start on a category with actual data.
            group = Group.values().first { ranked(observed, it).isNotEmpty() }
        }
        this.snapshot = observed
        render()
    }

    private fun ranked(data: ActiveTrafficRanking, group: Group) =
        HomeTrafficRankingDisplay.positiveRows(when (group) {
            Group.Apps -> data.applications
            Group.Websites -> data.websites
            Group.Nodes -> data.nodes
        })

    private fun render() {
        val hasSnapshot = snapshot != null
        val tabState = group to hasSnapshot
        if (tabState != previousTabState) tabs.forEachIndexed { i, tab ->
            val selected = group.ordinal == i
            tab.isSelected = selected
            tab.setTextColor(if (selected) selectedText else primary)
            tab.background = RippleDrawable(
                ColorStateList.valueOf(if (selected) selectedText and 0x33ffffff else primary and 0x1fffffff),
                GradientDrawable().apply {
                    cornerRadius = dp(16).toFloat()
                    setColor(if (selected) selectedBg else idleBg)
                },
                null,
            )
            tab.isEnabled = hasSnapshot
        }
        previousTabState = tabState
        val data = snapshot
        scope.setText(if (data?.sampled == true) R.string.home_rank_scope else R.string.home_rank_session)
        val valid = data?.let { ranked(it, group) }.orEmpty()
        val shown = valid.take(HomeTrafficRankingDisplay.visibleCount(valid.size, expanded))
        val status = when {
            data == null -> null
            !data.complete -> R.string.home_rank_partial
            valid.isEmpty() -> R.string.home_rank_empty
            else -> null
        }
        hint.visibility = if (status == null) GONE else VISIBLE
        status?.let(hint::setText)
        while (rows.size < shown.size) {
            val row = row()
            rows += row
            list.addView(row.container, spaced(8))
        }
        rows.forEachIndexed { index, row ->
            val value = shown.getOrNull(index)
            row.container.visibility = if (value == null) GONE else VISIBLE
            if (value == null) {
                row.name.setTextIfChanged("")
                row.bytes.setTextIfChanged("")
                row.bytes.contentDescription = null
                row.bar.progress = 0
            } else {
                val name = HomeTrafficRankingDisplay.safeName(value.name)
                row.name.setTextIfChanged(
                    name.ifBlank { context.getString(R.string.home_rank_unknown) })
                val upload = HomeAllowanceFormat.bytes(value.upload)
                val download = HomeAllowanceFormat.bytes(value.download)
                row.bytes.setTextIfChanged(context.getString(R.string.home_rank_bytes, upload, download))
                row.bytes.contentDescription = context.getString(R.string.home_rank_bytes_accessible, upload, download)
                val top = valid.first()
                row.bar.progress = HomeTrafficRankingDisplay.progress(value.upload, value.download, top.upload, top.download)
            }
        }
        more.visibility = if (valid.size > 3) VISIBLE else GONE
        more.setText(if (expanded) R.string.home_rank_less else R.string.home_rank_more)
        visibility = if (data == null) GONE else VISIBLE
    }

    private data class Row(val container: LinearLayout, val name: TextView, val bytes: TextView,
        val bar: com.google.android.material.progressindicator.LinearProgressIndicator)

    private fun row(): Row {
        val name = text(13f, primary, medium = true).apply {
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }
        val bytes = text(12f, muted).apply {
            fontFeatureSettings = "tnum"
            // Wrap on narrower screens without clipping either direction.
        }
        val bar = com.google.android.material.progressindicator.LinearProgressIndicator(context).apply {
            max = 1000
            trackThickness = dp(3)
            trackCornerRadius = dp(2)
            trackColor = idleBg
            setIndicatorColor(primary)
            isIndeterminate = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val container = LinearLayout(context).apply {
            orientation = VERTICAL
            addView(name)
            addView(bytes, spaced(2))
            addView(bar, spaced(4))
        }
        return Row(container, name, bytes, bar)
    }

    private fun text(size: Float, color: Int, medium: Boolean = false) =
        TextView(context).apply {
            textSize = size
            setTextColor(color)
            if (medium) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT)
        }

    private fun spaced(top: Int) = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT)
        .apply { topMargin = dp(top) }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()
    private fun TextView.setTextIfChanged(value: String) {
        if (!TextUtils.equals(text, value)) text = value
    }
}
