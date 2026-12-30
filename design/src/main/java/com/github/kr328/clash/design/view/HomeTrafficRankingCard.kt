package com.github.kr328.clash.design.view

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.util.AttributeSet
import android.util.LruCache
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.graphics.drawable.toBitmap
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.design.model.HomeTrafficRankingDisplay
import com.github.kr328.clash.design.model.HomeTrafficRankingPresentation
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/** Session rankings. Application artwork is resolved locally, never via an icon service. */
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
    private val presentation = HomeTrafficRankingPresentation()
    private var snapshot: ActiveTrafficRanking? = null
    private var live = false

    private data class AppInfo(val label: String, val icon: Bitmap?)
    private val apps = LruCache<String, AppInfo>(32)
    private var jobs: CoroutineScope? = null

    private val tabs: List<TextView>
    private val scope = text(12f, muted)
    private val openConnections = Button(context).apply {
        setText(R.string.connection_tools_connections)
        isAllCaps = false
        textSize = 13f
        setTextColor(primary)
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        minWidth = dp(48)
        minimumWidth = dp(48)
        minHeight = dp(48)
        minimumHeight = dp(48)
        setPadding(dp(8), dp(4), dp(8), dp(4))
        background = RippleDrawable(
            ColorStateList.valueOf(primary and 0x1fffffff),
            GradientDrawable().apply {
                cornerRadius = dp(16).toFloat()
                setColor(idleBg)
            },
            null,
        )
        isFocusable = true
        isClickable = true
        visibility = GONE
    }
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
        val title = text(16f, primary, medium = true).apply {
            setText(R.string.home_rank_title)
            androidx.core.view.ViewCompat.setAccessibilityHeading(this, true)
        }
        addView(HomeAdaptiveSummaryRow(context).apply {
            primaryTextWidthDp = 104f
            addView(LinearLayout(context).apply {
                orientation = VERTICAL
                addView(title)
                addView(scope)
            })
            addView(openConnections, android.view.ViewGroup.LayoutParams(
                LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
        }, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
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
                        if (group.ordinal == index) return@setOnClickListener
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

    fun setOnOpenConnectionsListener(onClick: () -> Unit) {
        openConnections.setOnClickListener {
            if (presentation.live && isShown) onClick()
        }
    }

    fun hasVisibleRanking(profileId: String?): Boolean =
        presentation.canOpenConnections(profileId, isShown)

    fun confirmProfile(profileId: String?) {
        presentation.confirmProfile(profileId)
        renderPresentation()
    }

    fun invalidateProfileConfirmation() {
        presentation.invalidateProfileConfirmation()
        renderPresentation()
    }

    fun pause() {
        presentation.pause()
        renderPresentation()
    }

    fun show(snapshot: ActiveTrafficRanking?) {
        presentation.observe(snapshot)
        renderPresentation()
    }

    private fun renderPresentation() {
        val observed = presentation.snapshot
        val observedLive = presentation.live
        if (snapshot == observed && live == observedLive) return
        val previous = snapshot
        if (observed == null || previous == null || previous.profileId != observed.profileId ||
            previous.generation != observed.generation) {
            expanded = false
            if (observed != null && ranked(observed, group).isEmpty()) {
                // A newly observed scope starts on a category with real data.
                group = Group.values().first { ranked(observed, it).isNotEmpty() }
            }
        }
        snapshot = observed
        live = observedLive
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
        openConnections.visibility = if (data == null) GONE else VISIBLE
        openConnections.isEnabled = live
        openConnections.setTextColor(if (live) primary else muted)
        val sampled = data?.sampled == true && !(group == Group.Nodes && data.sessionNodes)
        scope.setText(when {
            !live -> R.string.home_rank_previous_sample
            sampled -> R.string.home_rank_scope
            else -> R.string.home_rank_session
        })
        val valid = data?.let { ranked(it, group) }.orEmpty()
        val shown = valid.take(HomeTrafficRankingDisplay.visibleCount(valid.size, expanded))
        val status = when {
            data == null -> null
            valid.isEmpty() -> R.string.home_rank_empty
            !data.complete -> R.string.home_rank_partial
            else -> null
        }
        hint.visibility = if (status == null) GONE else VISIBLE
        status?.let(hint::setText)
        while (rows.size < shown.size) {
            val row = row()
            rows += row
            list.addView(row.container, spaced(12))
        }
        rows.forEachIndexed { index, row ->
            val value = shown.getOrNull(index)
            row.container.visibility = if (value == null) GONE else VISIBLE
            if (value == null) {
                row.reset()
                row.total.setTextIfChanged("")
                row.bytes.setTextIfChanged("")
                row.bytes.contentDescription = null
                row.bar.progress = 0
            } else {
                row.bindIdentity(group, HomeTrafficRankingDisplay.safeName(value.name))
                row.total.setTextIfChanged(HomeAllowanceFormat.bytes(value.bytes))
                val upload = HomeAllowanceFormat.bytes(value.upload)
                val download = HomeAllowanceFormat.bytes(value.download)
                row.bytes.setTextIfChanged(context.getString(R.string.home_rank_bytes, upload, download))
                row.bytes.contentDescription = context.getString(R.string.home_rank_bytes_accessible, upload, download)
                val top = valid.first()
                row.bar.progress = HomeTrafficRankingDisplay.progress(value.upload, value.download, top.upload, top.download)
            }
        }
        more.visibility = if (valid.size > HomeTrafficRankingDisplay.collapsedRows) VISIBLE else GONE
        more.setTextIfChanged(if (expanded) context.getString(R.string.home_rank_less)
            else context.getString(R.string.home_rank_more, valid.size))
        visibility = if (data == null) GONE else VISIBLE
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        jobs = MainScope()
        render()
    }

    override fun onDetachedFromWindow() {
        jobs?.cancel()
        jobs = null
        rows.forEach { it.reset() }
        apps.evictAll()
        super.onDetachedFromWindow()
    }

    private class Row(
        val container: LinearLayout, val icon: ImageView, val name: TextView, val total: TextView,
        val bytes: TextView, val bar: com.google.android.material.progressindicator.LinearProgressIndicator,
    ) {
        var key: Pair<Group, String>? = null
        var load: Job? = null
        fun reset() {
            load?.cancel()
            load = null
            key = null
            name.text = ""
            icon.setImageDrawable(null)
        }
    }

    private fun Row.bindIdentity(category: Group, value: String) {
        val identity = category to value
        if (key == identity) return
        reset()
        key = identity
        val (symbol, unknown) = when (category) {
            Group.Apps -> R.drawable.ic_baseline_apps to R.string.home_rank_unknown_app
            Group.Websites -> R.drawable.ic_settings_globe_line to R.string.home_rank_unknown_site
            Group.Nodes -> R.drawable.ic_home_node_outline to R.string.home_rank_unknown_node
        }
        icon.imageTintList = ColorStateList.valueOf(muted)
        icon.setPadding(dp(5), dp(5), dp(5), dp(5))
        icon.setImageResource(symbol)
        name.text = when {
            value.isBlank() -> context.getString(unknown)
            category == Group.Nodes && value == "DIRECT" -> context.getString(R.string.home_rank_direct)
            else -> value
        }
        if (category != Group.Apps || value.isBlank()) return
        fun applyApp(app: AppInfo) {
            name.setTextIfChanged(app.label)
            app.icon?.let {
                icon.imageTintList = null
                icon.setPadding(0, 0, 0, 0)
                icon.setImageBitmap(it)
            }
        }
        val cached = apps.get(value)
        if (cached != null) return applyApp(cached)
        val scope = jobs ?: run { key = null; return }
        val size = dp(32)
        load = scope.launch {
            val app = withContext(Dispatchers.IO) {
                try {
                    val pm = context.applicationContext.packageManager
                    val info = pm.getApplicationInfo(value, 0)
                    val label = HomeTrafficRankingDisplay.safeName(info.loadLabel(pm).toString()).ifBlank { value }
                    val bitmap = try { info.loadIcon(pm).toBitmap(size, size) } catch (_: Exception) { null }
                    AppInfo(label, bitmap)
                } catch (_: Exception) {
                    AppInfo(value, null)
                }
            }
            if (key != identity || !isAttachedToWindow) return@launch
            apps.put(value, app)
            applyApp(app)
        }
    }

    private fun row(): Row {
        val icon = ImageView(context).apply {
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val total = text(13f, primary, medium = true).apply {
            fontFeatureSettings = "tnum"
            gravity = Gravity.END
        }
        val name = text(14f, primary, medium = true).apply {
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
        val headline = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(name, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            addView(total, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
                marginStart = dp(8)
            })
        }
        val details = LinearLayout(context).apply {
            orientation = VERTICAL
            addView(headline)
            addView(bytes, spaced(1))
            addView(bar, spaced(5))
        }
        val container = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(icon, LayoutParams(dp(32), dp(32)).apply { marginEnd = dp(10) })
            addView(details, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        }
        return Row(container, icon, name, total, bytes, bar)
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
