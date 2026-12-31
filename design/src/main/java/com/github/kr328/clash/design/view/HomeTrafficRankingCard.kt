package com.github.kr328.clash.design.view

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.util.AttributeSet
import android.util.LruCache
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.app.AlertDialog
import androidx.core.graphics.drawable.toBitmap
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.design.model.HomeTrafficRankingDisplay
import com.github.kr328.clash.design.model.HomeTrafficRankingPresentation
import com.github.kr328.clash.design.model.HomeTrafficHistoryPresentation
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.component.LocalPurposeRouteSheet
import com.github.kr328.clash.service.traffic.TrafficHistoryClearResult
import com.github.kr328.clash.service.traffic.TrafficHistoryDimension
import com.github.kr328.clash.service.traffic.TrafficHistoryPeriod
import com.github.kr328.clash.service.traffic.TrafficHistoryRankKind
import com.github.kr328.clash.service.traffic.TrafficHistoryRead
import com.github.kr328.clash.service.traffic.TrafficHistoryScope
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
    private val stroke = context.resolveThemedColor(R.attr.colorCardStroke)
    private val selectedBg = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val selectedText = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val idleBg = context.resolveThemedColor(R.attr.colorSubtlePill)
    private val broomColor = run {
        val r = (primary ushr 16) and 255
        val g = (primary ushr 8) and 255
        val b = primary and 255
        if (r * 299 + g * 587 + b * 114 >= 128000) 0xFFD6DBE2.toInt() else 0xFFADB3BC.toInt()
    }
    private var group = Group.Apps
    private var expanded = false
    private val presentation = HomeTrafficRankingPresentation()
    private val history = HomeTrafficHistoryPresentation()
    private var snapshot: ActiveTrafficRanking? = null
    private var live = false
    private var verifiedProfile: String? = null
    private var liveReadProfile: String? = null
    private var renderedHistoryStatus = HomeTrafficHistoryPresentation.Status.HIDDEN
    private var historyActionRefresh: Boolean? = null
    private var historyDialog: AlertDialog? = null
    private var confirmedHistoryScope: TrafficHistoryScope? = null
    private var historyReadTicket: HomeTrafficHistoryPresentation.ReadTicket? = null
    private var submitHistoryClear: ((HomeTrafficHistoryPresentation.ClearCommand) -> Boolean)? = null
    private var refreshHistory: (() -> Unit)? = null

    private data class AppInfo(val label: String, val icon: Bitmap?)
    private val apps = LruCache<String, AppInfo>(32)
    private var jobs: CoroutineScope? = null

    private val tabs: List<TextView>
    private val connectionsLabel = text(13f, muted, medium = true).apply {
        setText(R.string.home_rank_connections)
        layoutParams = LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT)
    }
    private val connectionsChevron = ImageView(context).apply {
        setImageResource(R.drawable.ic_home_chevron)
        scaleType = ImageView.ScaleType.FIT_CENTER
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    private val connectionsTab = LinearLayout(context).apply {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER
        minimumWidth = dp(48)
        minimumHeight = dp(48)
        setPadding(dp(4), dp(8), dp(4), dp(8))
        isFocusable = true
        isClickable = true
        contentDescription = context.getString(R.string.connection_tools_connections)
        background = RippleDrawable(
            ColorStateList.valueOf(primary and 0x14ffffff),
            null,
            GradientDrawable().apply {
                cornerRadius = dp(10).toFloat()
                setColor(0xffffffff.toInt())
            },
        )
        addView(connectionsLabel)
        addView(connectionsChevron, LayoutParams(dp(12), dp(12)).apply { marginStart = dp(2) })
        visibility = GONE
    }
    private val scope = text(12f, muted).apply {
        visibility = GONE
    }
    private val historyAction = ImageButton(context).apply {
        scaleType = ImageView.ScaleType.CENTER_INSIDE
        setImageResource(R.drawable.ic_home_broom)
        imageTintList = ColorStateList.valueOf(broomColor)
        contentDescription = context.getString(R.string.home_history_clear)
        minimumWidth = dp(48)
        minimumHeight = dp(48)
        setPadding(dp(15), dp(15), dp(15), dp(15))
        background = RippleDrawable(
            ColorStateList.valueOf(primary and 0x1fffffff),
            null,
            GradientDrawable().apply {
                cornerRadius = dp(10).toFloat()
                setColor(0xffffffff.toInt())
            },
        )
        isFocusable = true
        isClickable = true
        visibility = GONE
        setOnClickListener {
            val view = historyView()
            if (view.canClear) showHistoryClearConfirmation()
            else if (view.status == HomeTrafficHistoryPresentation.Status.PREVIOUS ||
                view.status == HomeTrafficHistoryPresentation.Status.UNAVAILABLE) refreshHistory?.invoke()
        }
    }
    private val periodSelector = LinearLayout(context).apply {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        background = GradientDrawable().apply {
            cornerRadius = dp(11).toFloat()
            setColor(idleBg)
        }
        setPadding(dp(2), dp(2), dp(2), dp(2))
        visibility = GONE
    }
    private val periodTabs: List<TextView>
    private var previousPeriodState: Pair<TrafficHistoryPeriod, Boolean>? = null
    private val hint = text(12f, muted).apply {
        setPadding(dp(2), dp(4), dp(2), dp(4))
    }
    private val list = LinearLayout(context).apply {
        orientation = VERTICAL
        showDividers = SHOW_DIVIDER_MIDDLE
        dividerDrawable = InsetDrawable(
            GradientDrawable().apply {
                setSize(0, dp(1))
                setColor(stroke)
            },
            dp(42), 0, 0, 0,
        )
    }
    private val moreDivider = View(context).apply {
        setBackgroundColor(stroke)
        visibility = GONE
    }
    private val more = text(13f, primary, medium = true)
    private val rows = mutableListOf<Row>()
    private var previousTabState: Pair<Group, Boolean>? = null

    init {
        visibility = GONE
        orientation = VERTICAL
        setBackgroundResource(R.drawable.bg_home_dashboard_card)
        setPadding(dp(16), dp(14), dp(16), dp(8))
        val title = text(15.5f, primary, medium = true).apply {
            setText(R.string.home_rank_title)
            androidx.core.view.ViewCompat.setAccessibilityHeading(this, true)
        }
        periodTabs = HomeTrafficHistoryPresentation.periodOrder.mapIndexed { index, period ->
            Button(context).apply {
                text = when (period) {
                    TrafficHistoryPeriod.TODAY -> "D"
                    TrafficHistoryPeriod.THIS_MONTH -> "M"
                    TrafficHistoryPeriod.LAST_MONTH -> "L"
                }
                contentDescription = context.getString(when (period) {
                    TrafficHistoryPeriod.TODAY -> R.string.home_history_today
                    TrafficHistoryPeriod.THIS_MONTH -> R.string.home_history_this_month
                    TrafficHistoryPeriod.LAST_MONTH -> R.string.home_history_last_month
                })
                isAllCaps = false
                textSize = 11.5f
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                maxLines = 1
                minWidth = dp(48)
                minimumWidth = dp(48)
                minHeight = dp(48)
                minimumHeight = dp(48)
                backgroundTintList = null
                setPadding(dp(4), 0, dp(4), 0)
                isFocusable = true
                gravity = Gravity.CENTER
                periodSelector.addView(this, LayoutParams(LayoutParams.WRAP_CONTENT, dp(48)).apply {
                    if (index > 0) marginStart = dp(2)
                })
                setOnClickListener {
                    if (historyView().period == period) return@setOnClickListener
                    history.selectPeriod(period)
                    expanded = false
                    render()
                }
            }
        }
        addView(HomeAdaptiveSummaryRow(context).apply {
            primaryTextWidthDp = 104f
            addView(LinearLayout(context).apply {
                orientation = VERTICAL
                addView(title)
                scope.layoutParams = spaced(2)
                addView(scope)
            })
            addView(LinearLayout(context).apply {
                orientation = HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                addView(periodSelector, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
                addView(historyAction, LayoutParams(dp(48), dp(48)).apply {
                    marginStart = dp(4)
                })
            }, android.view.ViewGroup.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
        }, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        val selector = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        tabs = listOf(R.string.home_rank_apps, R.string.home_rank_websites, R.string.home_rank_nodes)
            .mapIndexed { index, label ->
                text(13f, muted, medium = true).apply {
                    setText(label)
                    gravity = Gravity.CENTER
                    minWidth = dp(48)
                    minimumWidth = dp(48)
                    minHeight = dp(48)
                    minimumHeight = dp(48)
                    setPadding(dp(4), dp(8), dp(4), dp(8))
                    isFocusable = true
                    isClickable = true
                    selector.addView(this, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, 1f))
                    setOnClickListener {
                        if (group.ordinal == index) return@setOnClickListener
                        group = Group.values()[index]
                        expanded = false
                        render()
                    }
                }
            }
        selector.addView(connectionsTab, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, 1f))
        // Natural labels remain readable at large fonts; fill the row when they fit.
        addView(HorizontalScrollView(context).apply {
            isFillViewport = true
            isHorizontalScrollBarEnabled = false
            addView(selector, FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
        }, spaced(4))
        addView(View(context).apply { setBackgroundColor(stroke) }, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))
        addView(hint, spaced(8))
        addView(list, spaced(2))
        addView(moreDivider, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)).apply { topMargin = dp(2) })
        more.apply {
            gravity = Gravity.CENTER
            minHeight = dp(48)
            isFocusable = true
            isClickable = true
            setBackgroundResource(R.drawable.bg_home_card_press)
            setOnClickListener { expanded = !expanded; render() }
        }
        addView(more, spaced(2))
        render()
    }

    private fun historyView() = history.view(System.currentTimeMillis(),
        verifiedProfile != null && liveReadProfile == verifiedProfile &&
            confirmedHistoryScope?.profileId?.toString() == verifiedProfile)

    fun setOnOpenConnectionsListener(onClick: () -> Unit) {
        connectionsTab.setOnClickListener {
            if (hasVisibleRanking(verifiedProfile)) onClick()
        }
    }

    fun hasVisibleRanking(profileId: String?): Boolean {
        val past = historyView()
        return if (past.visible) isShown && profileId != null &&
            profileId == liveReadProfile && past.canOpenActiveConnections
        else presentation.canOpenConnections(profileId, isShown)
    }

    fun setHistoryActions(
        onClear: (HomeTrafficHistoryPresentation.ClearCommand) -> Boolean,
        onRefresh: () -> Unit,
    ) {
        submitHistoryClear = onClear
        refreshHistory = onRefresh
    }

    fun confirmHistoryScope(scope: TrafficHistoryScope?) {
        val changed = confirmedHistoryScope != scope
        confirmedHistoryScope = scope
        history.confirmScope(scope)
        if (changed) {
            historyReadTicket = null
            historyDialog?.dismiss()
            render()
        } else refreshHistoryClock()
    }

    fun invalidateHistoryScope() {
        confirmedHistoryScope = null
        historyReadTicket = null
        history.invalidateScopeConfirmation()
        historyDialog?.dismiss()
        render()
    }

    fun pauseHistory() {
        historyReadTicket = null
        history.pause()
        historyDialog?.dismiss()
        render()
    }

    fun beginHistoryRead(): HomeTrafficHistoryPresentation.ReadTicket? =
        history.beginRead().also {
            if (it != null) {
                historyReadTicket = it
                if (historyView().visible) render()
            }
        }

    fun finishHistoryRead(ticket: HomeTrafficHistoryPresentation.ReadTicket, result: TrafficHistoryRead): Boolean {
        if (historyReadTicket === ticket) historyReadTicket = null
        return history.finishRead(ticket, result).also { render() }
    }

    fun finishHistoryClear(command: HomeTrafficHistoryPresentation.ClearCommand, result: TrafficHistoryClearResult): Boolean =
        history.finishClear(command, result).also { render() }

    fun refreshHistoryClock() {
        if (renderedHistoryStatus != historyView().status) render()
    }

    private fun showHistoryClearConfirmation() {
        if (historyDialog != null || submitHistoryClear == null || !isAttachedToWindow || !isShown) return
        val prompt = history.requestClearConfirmation(System.currentTimeMillis()) ?: return
        render()
        val dialog = MaterialAlertDialogBuilder(context)
            .setTitle(R.string.home_history_clear_title)
            .setMessage(R.string.home_history_clear_message)
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.home_history_clear) { _, _ ->
                val command = history.confirmClear(prompt, System.currentTimeMillis())
                if (command != null && submitHistoryClear?.invoke(command) != true)
                    history.finishClear(command, TrafficHistoryClearResult.Unavailable)
                render()
            }.create()
        historyDialog = dialog
        dialog.setOnDismissListener {
            history.cancelClearConfirmation(prompt)
            if (historyDialog === dialog) historyDialog = null
            render()
        }
        try {
            dialog.show()
        } catch (_: android.view.WindowManager.BadTokenException) {
            history.cancelClearConfirmation(prompt)
            historyDialog = null
            render()
        }
    }

    fun confirmProfile(profileId: String?) {
        if (verifiedProfile != profileId) liveReadProfile = null
        verifiedProfile = profileId
        presentation.confirmProfile(profileId)
        renderPresentation()
    }

    fun invalidateProfileConfirmation() {
        verifiedProfile = null
        liveReadProfile = null
        presentation.invalidateProfileConfirmation()
        renderPresentation()
    }

    fun pause() {
        val changedLiveRead = liveReadProfile != null
        liveReadProfile = null
        presentation.pause()
        renderPresentation()
        if (changedLiveRead && historyView().visible) render()
    }

    fun show(snapshot: ActiveTrafficRanking?) {
        val previousLiveRead = liveReadProfile
        liveReadProfile = snapshot?.profileId?.takeIf { it == verifiedProfile }
        presentation.observe(snapshot)
        renderPresentation()
        if (previousLiveRead != liveReadProfile && historyView().visible) render()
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
                group = Group.values().firstOrNull { ranked(observed, it).isNotEmpty() } ?: Group.Apps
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

    private data class DisplayRow(val name: String, val upload: Long, val download: Long, val other: Boolean = false) {
        val bytes: Long get() = if (Long.MAX_VALUE - upload < download) Long.MAX_VALUE else upload + download
    }

    private fun stylePeriodTab(tab: TextView, selected: Boolean, enabled: Boolean) {
        tab.isSelected = selected
        tab.setTextColor(if (selected) selectedText else muted)
        tab.background = insetPill(
            fillColor = if (selected) selectedBg else 0x00000000,
            rippleColor = if (selected) selectedText and 0x33ffffff else primary and 0x1fffffff,
            cornerRadiusDp = 9,
            insetVerticalDp = 6,
        )
        tab.isEnabled = enabled
    }

    private fun styleCategoryTab(tab: TextView, selected: Boolean, enabled: Boolean) {
        tab.isSelected = selected
        tab.setTextColor(if (selected) primary else muted)
        val mask = GradientDrawable().apply {
            cornerRadius = dp(10).toFloat()
            setColor(0xffffffff.toInt())
        }
        val indicator = if (selected) UnderlineIndicator(primary, dp(2), dp(18), dp(2).toFloat()) else null
        tab.background = RippleDrawable(ColorStateList.valueOf(primary and 0x14ffffff), indicator, mask)
        tab.isEnabled = enabled
    }

    private fun render() {
        val past = historyView()
        renderedHistoryStatus = past.status
        val hasSnapshot = past.visible || snapshot != null
        val periodEnabled = past.visible && past.status != HomeTrafficHistoryPresentation.Status.CLEARING &&
            past.status != HomeTrafficHistoryPresentation.Status.CLEAR_CONFIRMATION
        val periodState = past.period to periodEnabled
        if (periodState != previousPeriodState) periodTabs.forEachIndexed { index, tab ->
            stylePeriodTab(tab, HomeTrafficHistoryPresentation.periodOrder[index] == past.period, periodEnabled)
        }
        previousPeriodState = periodState
        periodSelector.visibility = if (past.visible) VISIBLE else GONE
        val tabState = group to hasSnapshot
        if (tabState != previousTabState) tabs.forEachIndexed { i, tab ->
            styleCategoryTab(tab, group.ordinal == i, hasSnapshot)
        }
        previousTabState = tabState
        val data = snapshot
        val canOpen = if (past.visible) past.canOpenActiveConnections else live
        connectionsTab.visibility = if (hasSnapshot) VISIBLE else GONE
        connectionsTab.isEnabled = canOpen
        val connColor = if (canOpen) primary else muted
        connectionsLabel.setTextColor(connColor)
        connectionsLabel.alpha = if (canOpen) 0.85f else 0.45f
        connectionsChevron.imageTintList = ColorStateList.valueOf(connColor)
        connectionsChevron.alpha = if (canOpen) 0.55f else 0.30f
        historyAction.visibility = if (past.visible) VISIBLE else GONE
        val canRefresh = past.status == HomeTrafficHistoryPresentation.Status.PREVIOUS ||
            past.status == HomeTrafficHistoryPresentation.Status.UNAVAILABLE
        historyAction.isEnabled = past.canClear || canRefresh && historyReadTicket == null
        if (historyActionRefresh != canRefresh) {
            historyActionRefresh = canRefresh
            historyAction.setImageResource(if (canRefresh) R.drawable.ic_home_sync_outline else R.drawable.ic_home_broom)
            historyAction.contentDescription = context.getString(if (canRefresh) R.string.refresh else R.string.home_history_clear)
        }
        historyAction.alpha = if (historyAction.isEnabled) 1f else 0.36f
        val scopeRes = when {
            past.visible -> when (past.status) {
                HomeTrafficHistoryPresentation.Status.PREVIOUS -> R.string.home_history_previous
                HomeTrafficHistoryPresentation.Status.UNAVAILABLE -> R.string.home_history_unavailable
                HomeTrafficHistoryPresentation.Status.CLEARING -> R.string.home_history_clearing
                else -> null
            }
            !live -> R.string.home_rank_previous_sample
            data?.sampled == true && !(group == Group.Nodes && data.sessionNodes) -> R.string.home_rank_scope
            else -> null
        }
        scope.visibility = if (scopeRes == null) GONE else VISIBLE
        scopeRes?.let { scope.setTextIfChanged(context.getString(it)) }
        val dimension = when (group) {
            Group.Apps -> TrafficHistoryDimension.APPLICATION
            Group.Websites -> TrafficHistoryDimension.WEBSITE
            Group.Nodes -> TrafficHistoryDimension.NODE
        }
        // Never mix live/cached session rows into a confirmed historical period.
        val valid = if (past.visible) past.data?.rows?.get(dimension).orEmpty().map {
            DisplayRow(it.label, it.upload, it.download, it.kind == TrafficHistoryRankKind.OTHER)
        } else data?.let { ranked(it, group) }.orEmpty().map { DisplayRow(it.name, it.upload, it.download) }
        val shown = valid.take(HomeTrafficRankingDisplay.visibleCount(valid.size, expanded))
        val status = when {
            past.visible -> if (past.data != null && valid.isEmpty()) R.string.home_history_no_observed_bytes else null
            data == null -> null
            valid.isEmpty() -> R.string.home_rank_empty
            !data.complete -> R.string.home_rank_partial
            else -> null
        }
        hint.visibility = if (status == null) GONE else VISIBLE
        status?.let { hint.setTextIfChanged(context.getString(it)) }
        while (rows.size < shown.size) {
            val row = row()
            rows += row
            list.addView(row.container, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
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
                row.bindIdentity(group, HomeTrafficRankingDisplay.safeName(value.name), value.other, past.visible)
                row.total.setTextIfChanged(HomeAllowanceFormat.bytes(value.bytes))
                val upload = HomeAllowanceFormat.bytes(value.upload)
                val download = HomeAllowanceFormat.bytes(value.download)
                row.bytes.setTextIfChanged(context.getString(R.string.home_rank_bytes, upload, download))
                row.bytes.contentDescription = context.getString(R.string.home_rank_bytes_accessible, upload, download)
                val top = valid.first()
                row.bar.progress = HomeTrafficRankingDisplay.progress(value.upload, value.download, top.upload, top.download)
            }
        }
        val showMore = valid.size > HomeTrafficRankingDisplay.collapsedRows
        moreDivider.visibility = if (showMore) VISIBLE else GONE
        more.visibility = if (showMore) VISIBLE else GONE
        more.setTextIfChanged(if (expanded) context.getString(R.string.home_rank_less)
            else context.getString(R.string.home_rank_more, valid.size))
        visibility = if (hasSnapshot) VISIBLE else GONE
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        jobs = MainScope()
        render()
    }

    override fun onDetachedFromWindow() {
        historyDialog?.dismiss()
        jobs?.cancel()
        jobs = null
        rows.forEach { it.reset() }
        apps.evictAll()
        super.onDetachedFromWindow()
    }

    private data class RowIdentity(val group: Group, val name: String, val other: Boolean, val historical: Boolean)

    private class Row(
        val container: LinearLayout, val icon: ImageView, val name: TextView, val total: TextView,
        val bytes: TextView, val bar: com.google.android.material.progressindicator.LinearProgressIndicator,
    ) {
        var key: RowIdentity? = null
        var load: Job? = null
        fun reset() {
            load?.cancel()
            load = null
            key = null
            name.text = ""
            icon.setImageDrawable(null)
        }
    }

    private fun Row.bindIdentity(category: Group, value: String, other: Boolean, historical: Boolean) {
        val identity = RowIdentity(category, value, other, historical)
        if (key == identity) return
        reset()
        key = identity
        val (symbol, unknown) = when (category) {
            Group.Apps -> R.drawable.ic_baseline_apps to R.string.home_rank_unknown_app
            Group.Websites -> R.drawable.ic_settings_globe_line to R.string.home_rank_unknown_site
            Group.Nodes -> R.drawable.ic_home_node_outline to R.string.home_rank_unknown_node
        }
        icon.imageTintList = ColorStateList.valueOf(muted)
        icon.background = GradientDrawable().apply {
            cornerRadius = dp(9).toFloat()
            setColor(idleBg)
        }
        icon.setPadding(dp(6), dp(6), dp(6), dp(6))
        icon.setImageResource(symbol)
        name.text = when {
            other -> context.getString(R.string.home_history_other)
            value.isBlank() -> context.getString(unknown)
            historical && category == Group.Websites && value.startsWith("service:") ->
                LocalPurposeKind.fromWire(value.removePrefix("service:"))?.let {
                    context.getString(LocalPurposeRouteSheet.purposeLabelRes(it))
                } ?: context.getString(unknown)
            category == Group.Nodes && value == "DIRECT" -> context.getString(R.string.home_rank_direct)
            else -> value
        }
        if (other || category != Group.Apps || value.isBlank()) return
        fun applyApp(app: AppInfo) {
            name.setTextIfChanged(app.label)
            app.icon?.let {
                icon.background = null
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
            maxLines = 1
        }
        val name = text(14f, primary, medium = true).apply {
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        val bytes = text(11.5f, muted).apply {
            fontFeatureSettings = "tnum"
            // Wrap on narrower screens without clipping either direction.
        }
        val bar = com.google.android.material.progressindicator.LinearProgressIndicator(context).apply {
            max = 1000
            trackThickness = dp(3)
            trackCornerRadius = dp(2)
            trackColor = idleBg
            setIndicatorColor((primary and 0x00ffffff) or 0xcc000000.toInt())
            isIndeterminate = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val headline = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(name, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            addView(total, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
                marginStart = dp(10)
            })
        }
        val details = LinearLayout(context).apply {
            orientation = VERTICAL
            addView(headline)
            addView(bytes, spaced(2))
            addView(bar, spaced(5))
        }
        val container = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(10), 0, dp(10))
            addView(icon, LayoutParams(dp(32), dp(32)).apply { marginEnd = dp(10) })
            addView(details, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        }
        return Row(container, icon, name, total, bytes, bar)
    }

    private fun insetPill(
        fillColor: Int,
        rippleColor: Int,
        cornerRadiusDp: Int,
        insetVerticalDp: Int,
        strokeColor: Int = 0,
    ): InsetDrawable {
        val ripple = RippleDrawable(
            ColorStateList.valueOf(rippleColor),
            GradientDrawable().apply {
                cornerRadius = dp(cornerRadiusDp).toFloat()
                setColor(fillColor)
                if (strokeColor != 0) setStroke(dp(1), strokeColor)
            },
            null,
        )
        return InsetDrawable(ripple, 0, dp(insetVerticalDp), 0, dp(insetVerticalDp))
    }

    private class UnderlineIndicator(
        color: Int,
        private val barHeight: Int,
        private val insetX: Int,
        private val radius: Float,
    ) : android.graphics.drawable.Drawable() {
        private val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
            this.color = color
            style = android.graphics.Paint.Style.FILL
        }
        private val rect = android.graphics.RectF()

        override fun draw(canvas: android.graphics.Canvas) {
            val b = bounds
            val left = (b.left + insetX).toFloat().coerceAtMost(b.centerX().toFloat())
            val right = (b.right - insetX).toFloat().coerceAtLeast(b.centerX().toFloat())
            rect.set(left, (b.bottom - barHeight).toFloat(), right, b.bottom.toFloat())
            canvas.drawRoundRect(rect, radius, radius, paint)
        }

        override fun setAlpha(alpha: Int) {
            paint.alpha = alpha
        }

        override fun setColorFilter(colorFilter: android.graphics.ColorFilter?) {
            paint.colorFilter = colorFilter
        }

        @Deprecated("Deprecated in Java")
        override fun getOpacity(): Int = android.graphics.PixelFormat.TRANSLUCENT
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
