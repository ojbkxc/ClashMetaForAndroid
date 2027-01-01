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
import com.github.kr328.clash.core.model.ActiveConnectionPageWire
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.design.ConnectionsDesign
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
    enum class Group { Apps, Websites, Connections }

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
    private var collapsed = false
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
    private var lastRanking = Group.Apps
    private val scope = text(12f, muted).apply {
        visibility = GONE
    }
    private val headerTarget = dp(48)
    private val headerIcon = dp(18)
    private val headerInset = (headerTarget - headerIcon) / 2

    private fun headerButtonParams() = LayoutParams(headerTarget, headerTarget)

    private val historyAction = ImageButton(context).apply {
        scaleType = ImageView.ScaleType.CENTER_INSIDE
        setImageResource(R.drawable.ic_home_broom)
        imageTintList = ColorStateList.valueOf(broomColor)
        contentDescription = context.getString(R.string.home_history_clear)
        minimumWidth = dp(48)
        minimumHeight = dp(48)
        setPadding(headerInset, headerInset, headerInset, headerInset)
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
            if (group == Group.Connections) {
                refreshConnections()
                return@setOnClickListener
            }
            val view = historyView()
            if (view.canClear) showHistoryClearConfirmation()
            else if (view.status == HomeTrafficHistoryPresentation.Status.PREVIOUS ||
                view.status == HomeTrafficHistoryPresentation.Status.UNAVAILABLE) refreshHistory?.invoke()
        }
    }
    private val periodSelector = LinearLayout(context).apply {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        visibility = GONE
    }
    private val periodTabs: List<TextView>
    private var previousPeriodState: Pair<TrafficHistoryPeriod, Boolean>? = null
    private val hint = text(12f, muted).apply {
        setPadding(dp(2), dp(4), dp(2), dp(4))
    }
    private fun rankingList() = LinearLayout(context).apply {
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
    private val list = rankingList()
    private val connectionList = rankingList().apply { visibility = GONE }
    val connections: ConnectionsDesign = ConnectionsDesign(context, scope, historyAction, connectionList, ::connectionRow)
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
        val body = LinearLayout(context).apply { orientation = VERTICAL }
        val title = text(15.5f, primary, medium = true).apply {
            setText(R.string.home_rank_title)
        }
        val arrow = ImageView(context).apply {
            setImageResource(R.drawable.ic_settings_disclosure)
            imageTintList = ColorStateList.valueOf(muted)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val heading = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = headerTarget
            isFocusable = true
            setBackgroundResource(R.drawable.bg_home_card_press)
            addView(title, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
            addView(arrow, LayoutParams(dp(20), dp(20)).apply { marginStart = dp(4) })
            androidx.core.view.ViewCompat.setAccessibilityHeading(this, true)
        }
        fun updateDisclosure() {
            arrow.rotation = if (collapsed) 0f else 180f
            androidx.core.view.ViewCompat.setStateDescription(heading, context.getString(
                if (collapsed) R.string.local_purpose_section_collapsed else R.string.local_purpose_section_expanded
            ))
            body.visibility = if (collapsed) GONE else VISIBLE
        }
        heading.setOnClickListener {
            collapsed = !collapsed
            if (collapsed) leaveConnections()
            updateDisclosure()
            render()
        }
        updateDisclosure()
        periodTabs = HomeTrafficHistoryPresentation.periodOrder.map { period ->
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
                textSize = 12f
                includeFontPadding = false
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                maxLines = 1
                minWidth = dp(48)
                minimumWidth = dp(48)
                minHeight = dp(48)
                minimumHeight = dp(48)
                backgroundTintList = null
                isFocusable = true
                gravity = Gravity.CENTER
                periodSelector.addView(this, headerButtonParams())
                setOnClickListener {
                    if (historyView().period == period) return@setOnClickListener
                    history.selectPeriod(period)
                    expanded = false
                    render()
                }
            }
        }
        addView(HomeAdaptiveSummaryRow(context).apply {
            // The measured title already includes locale and font scaling.
            primaryTextWidthDp = 0f
            primaryChromeWidthDp = title.paint.measureText(title.text.toString()) / resources.displayMetrics.density + 26f
            addView(LinearLayout(context).apply {
                orientation = VERTICAL
                addView(heading)
                scope.layoutParams = spaced(2)
                addView(scope)
            })
            addView(LinearLayout(context).apply {
                orientation = HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                addView(periodSelector, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
                addView(historyAction, headerButtonParams())
            }, android.view.ViewGroup.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
        }, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        val selector = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        tabs = listOf(R.string.home_rank_apps, R.string.home_rank_websites, R.string.home_rank_connections)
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
                        val selected = Group.values()[index]
                        if (selected == Group.Connections) {
                            if (!hasVisibleRanking(verifiedProfile)) return@setOnClickListener
                            lastRanking = group
                        } else {
                            leaveConnections()
                        }
                        group = selected
                        expanded = false
                        render()
                        if (group == Group.Connections) refreshConnections()
                    }
                }
            }
        // Natural labels remain readable at large fonts; fill the row when they fit.
        body.addView(HorizontalScrollView(context).apply {
            isFillViewport = true
            isHorizontalScrollBarEnabled = false
            addView(selector, FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
        }, spaced(4))
        body.addView(View(context).apply { setBackgroundColor(stroke) }, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))
        body.addView(hint, spaced(8))
        body.addView(list, spaced(2))
        body.addView(connectionList, spaced(2))
        body.addView(connections.pager, spaced(2))
        body.addView(moreDivider, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)).apply { topMargin = dp(2) })
        more.apply {
            gravity = Gravity.CENTER
            minHeight = dp(48)
            isFocusable = true
            isClickable = true
            setBackgroundResource(R.drawable.bg_home_card_press)
            setOnClickListener { expanded = !expanded; render() }
        }
        body.addView(more, spaced(2))
        addView(body, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        render()
    }

    private fun historyView() = history.view(System.currentTimeMillis(),
        verifiedProfile != null && liveReadProfile == verifiedProfile &&
            confirmedHistoryScope?.profileId?.toString() == verifiedProfile)

    private fun refreshConnections() {
        connections.onRequest(ConnectionsDesign.Request.Refresh)
    }

    private fun leaveConnections() {
        if (group != Group.Connections) return
        group = lastRanking
        connections.onRequest(ConnectionsDesign.Request.Close)
    }

    fun connectionsVisible(profileId: String?): Boolean =
        !collapsed && group == Group.Connections && hasVisibleRanking(profileId)

    private fun hasVisibleRanking(profileId: String?): Boolean {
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
            leaveConnections()
            historyReadTicket = null
            historyDialog?.dismiss()
            render()
        } else refreshHistoryClock()
    }

    fun invalidateHistoryScope() {
        leaveConnections()
        confirmedHistoryScope = null
        historyReadTicket = null
        history.invalidateScopeConfirmation()
        historyDialog?.dismiss()
        render()
    }

    fun pauseHistory() {
        leaveConnections()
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
        if (verifiedProfile != profileId) {
            leaveConnections()
            liveReadProfile = null
        }
        verifiedProfile = profileId
        presentation.confirmProfile(profileId)
        renderPresentation()
    }

    fun invalidateProfileConfirmation() {
        leaveConnections()
        verifiedProfile = null
        liveReadProfile = null
        presentation.invalidateProfileConfirmation()
        renderPresentation()
    }

    fun pause() {
        leaveConnections()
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
        if (snapshot == observed && live == observedLive) {
            if (previousTabState?.first != group) render()
            return
        }
        val previous = snapshot
        if (observed == null || previous == null || previous.profileId != observed.profileId ||
            previous.generation != observed.generation) {
            expanded = false
            if (previous != null && observed != null && previous.generation != observed.generation)
                leaveConnections()
            if (group != Group.Connections && observed != null && ranked(observed, group).isEmpty()) {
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
            Group.Connections -> emptyList()
        })

    private data class DisplayRow(val name: String, val upload: Long, val download: Long, val other: Boolean = false)

    private fun totalBytes(upload: Long, download: Long): String =
        HomeAllowanceFormat.bytes(if (Long.MAX_VALUE - upload < download) Long.MAX_VALUE else upload + download)

    private fun stylePeriodTab(tab: TextView, selected: Boolean, enabled: Boolean) {
        tab.isSelected = selected
        tab.setTextColor(if (selected) selectedText else muted)
        // Match the broom at normal scale. Allow the chip to grow around enlarged text.
        val glyph = maxOf(headerIcon, kotlin.math.ceil(tab.paint.fontSpacing).toInt() + dp(2))
        val inset = ((headerTarget - glyph) / 2).coerceAtLeast(0)
        val chip = GradientDrawable().apply {
            cornerRadius = dp(5).toFloat()
            setColor(if (selected) selectedBg else idleBg)
        }
        tab.background = RippleDrawable(
            ColorStateList.valueOf(primary and 0x14ffffff),
            InsetDrawable(chip, inset),
            GradientDrawable().apply {
                cornerRadius = dp(10).toFloat()
                setColor(0xffffffff.toInt())
            },
        )
        tab.setPadding(0, 0, 0, 0)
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
        visibility = if (hasSnapshot) VISIBLE else GONE
        if (collapsed) {
            scope.visibility = GONE
            periodSelector.visibility = GONE
            historyAction.visibility = GONE
            return
        }
        val canOpen = if (past.visible) past.canOpenActiveConnections else live
        if (!canOpen) leaveConnections()
        val showingConnections = group == Group.Connections
        val periodEnabled = past.visible && past.status != HomeTrafficHistoryPresentation.Status.CLEARING &&
            past.status != HomeTrafficHistoryPresentation.Status.CLEAR_CONFIRMATION
        val periodState = past.period to periodEnabled
        if (periodState != previousPeriodState) periodTabs.forEachIndexed { index, tab ->
            stylePeriodTab(tab, HomeTrafficHistoryPresentation.periodOrder[index] == past.period, periodEnabled)
        }
        previousPeriodState = periodState
        val tabState = group to hasSnapshot
        if (tabState != previousTabState) tabs.forEachIndexed { i, tab ->
            styleCategoryTab(tab, group.ordinal == i, hasSnapshot)
        }
        previousTabState = tabState
        tabs[Group.Connections.ordinal].apply {
            isEnabled = canOpen
            alpha = if (canOpen) 1f else 0.45f
        }
        list.visibility = if (showingConnections) GONE else VISIBLE
        connectionList.visibility = if (showingConnections) VISIBLE else GONE
        val canRefresh = showingConnections || past.status == HomeTrafficHistoryPresentation.Status.PREVIOUS ||
            past.status == HomeTrafficHistoryPresentation.Status.UNAVAILABLE
        if (historyActionRefresh != canRefresh) {
            historyActionRefresh = canRefresh
            historyAction.setImageResource(if (canRefresh) R.drawable.ic_home_sync_outline else R.drawable.ic_home_broom)
            historyAction.contentDescription = context.getString(if (canRefresh) R.string.refresh else R.string.home_history_clear)
        }
        if (showingConnections) {
            // Ranking ticks must not replace the current page, expanded rows or loading state.
            periodSelector.visibility = GONE
            historyAction.visibility = VISIBLE
            scope.visibility = VISIBLE
            hint.visibility = GONE
            more.visibility = GONE
            moreDivider.visibility = GONE
            return
        }
        val data = snapshot
        periodSelector.visibility = if (past.visible) VISIBLE else GONE
        historyAction.visibility = if (past.visible) VISIBLE else GONE
        historyAction.isEnabled = past.canClear || canRefresh && historyReadTicket == null
        historyAction.alpha = if (historyAction.isEnabled) 1f else 0.36f
        val scopeRes = when {
            past.visible -> when (past.status) {
                HomeTrafficHistoryPresentation.Status.PREVIOUS -> R.string.home_history_previous
                HomeTrafficHistoryPresentation.Status.UNAVAILABLE -> R.string.home_history_unavailable
                HomeTrafficHistoryPresentation.Status.CLEARING -> R.string.home_history_clearing
                else -> null
            }
            !live -> R.string.home_rank_previous_sample
            else -> null
        }
        scope.visibility = if (scopeRes == null) GONE else VISIBLE
        scopeRes?.let { scope.setTextIfChanged(context.getString(it)) }
        val dimension = when (group) {
            Group.Apps -> TrafficHistoryDimension.APPLICATION
            Group.Websites -> TrafficHistoryDimension.WEBSITE
            Group.Connections -> return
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
                row.total.setTextIfChanged(totalBytes(value.upload, value.download))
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
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        jobs = MainScope()
        render()
    }

    override fun onDetachedFromWindow() {
        leaveConnections()
        historyDialog?.dismiss()
        jobs?.cancel()
        jobs = null
        rows.forEach { it.reset() }
        apps.evictAll()
        super.onDetachedFromWindow()
    }

    private data class RowIdentity(val group: Group, val name: String, val other: Boolean, val historical: Boolean)

    private class Row(
        val container: LinearLayout, val details: LinearLayout, val icon: ImageView, val name: TextView, val total: TextView,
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
            Group.Connections -> R.drawable.ic_settings_network_line to R.string.connection_details_unknown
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

    private fun connectionRow(value: ActiveConnectionPageWire.Row, progress: Int): View {
        val row = row()
        row.bindIdentity(Group.Connections, connections.state(value.destination, value.destinationState), false, false)
        val app = text(12f, muted).apply {
            text = connections.state(value.app, value.appState)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        row.details.addView(app, 1, spaced(2))
        val upload = value.upload
        val download = value.download
        val missing = connections.state(null, value.counterState)
        val up = upload?.let { HomeAllowanceFormat.bytes(it) } ?: missing
        val down = download?.let { HomeAllowanceFormat.bytes(it) } ?: missing
        row.bytes.text = context.getString(R.string.home_rank_bytes, up, down)
        row.bytes.contentDescription = context.getString(R.string.home_rank_bytes_accessible, up, down)
        if (upload != null && download != null) {
            row.total.text = totalBytes(upload, download)
            row.bar.progress = progress
        } else {
            row.total.visibility = GONE
            row.bar.visibility = GONE
        }
        val detail = text(12f, muted).apply { visibility = GONE }
        row.details.addView(detail, spaced(6))
        val chevron = ImageView(context).apply {
            setImageResource(R.drawable.ic_home_chevron)
            imageTintList = ColorStateList.valueOf(muted)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        row.container.addView(chevron, LayoutParams(dp(16), dp(16)).apply { marginStart = dp(6) })
        row.container.setBackgroundResource(R.drawable.bg_home_card_press)
        row.container.isFocusable = true
        row.container.setOnClickListener {
            val open = detail.visibility != VISIBLE
            if (open) detail.text = connections.details(value)
            detail.visibility = if (open) VISIBLE else GONE
            row.name.maxLines = if (open) Int.MAX_VALUE else 1
            app.maxLines = row.name.maxLines
            chevron.rotation = if (open) 90f else 0f
        }
        return row.container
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
        return Row(container, details, icon, name, total, bytes, bar)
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
