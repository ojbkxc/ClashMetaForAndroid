package com.github.kr328.clash.design

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.RippleDrawable
import android.text.Editable
import android.text.TextWatcher
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.viewpager2.widget.ViewPager2
import androidx.core.view.doOnLayout
import androidx.core.widget.TextViewCompat
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.design.adapter.ProxyAdapter
import com.github.kr328.clash.design.adapter.ProxyPageAdapter
import com.github.kr328.clash.design.component.ProxyMenu
import com.github.kr328.clash.design.component.RouteRegionSheet
import com.github.kr328.clash.design.component.showRoutePurposePicker
import com.github.kr328.clash.design.component.ProxyViewConfig
import com.github.kr328.clash.design.component.NodeActionsDialog
import com.github.kr328.clash.design.component.describeRouteLatency
import com.github.kr328.clash.design.component.NodeShareResultDialog
import com.github.kr328.clash.design.databinding.DesignProxyBinding
import com.github.kr328.clash.design.model.RouteLatencyLabel
import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.model.RouteScope
import com.github.kr328.clash.design.model.RouteGrid
import com.github.kr328.clash.design.model.LocalPurposeEntryGate
import com.github.kr328.clash.design.model.RouteListHint
import com.github.kr328.clash.design.model.RouteRegionFilter
import com.github.kr328.clash.design.model.RouteRegionPreset
import com.github.kr328.clash.design.model.RegionSheetLayout
import com.github.kr328.clash.design.model.RouteNodePresentation
import com.github.kr328.clash.design.model.RouteTestContext
import com.github.kr328.clash.design.model.NodeShareInteraction
import com.github.kr328.clash.design.model.NodeShareUri
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.root
import com.google.android.material.tabs.TabLayoutMediator
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class ProxyDesign(
    context: Context,
    private var overrideMode: TunnelState.Mode?,
    private var effectiveMode: TunnelState.Mode,
    private val groupNames: List<String>,
    private val manualGroups: Set<String>,
    private val uiStore: UiStore,
) : Design<ProxyDesign.Request>(context) {
    sealed class Request {
        object ReloadAll : Request()
        object RefreshNetwork : Request()
        object Filter : Request()
        object OpenAppRouting : Request()
        object ChoosePurpose : Request()
        data class OpenLocalPurposeRoutes(val ticket: LocalPurposeEntryGate.Ticket) : Request()
        object ReLaunch : Request()
        class QueryNodeShare(val session: NodeShareInteraction.Session) : Request()
        class ExportNodeShare(val session: NodeShareInteraction.Session, val ticket: String) : Request()

        data class PatchMode(val mode: TunnelState.Mode?) : Request()
        data class Visit(val index: Int) : Request()
        data class Reload(val index: Int) : Request()
        data class Select(val index: Int, val name: String, val pageEpoch: Long) : Request()
        sealed class ManualTest(val index: Int, val origin: RouteTestContext) : Request() {
            class Direct(index: Int, val nodeId: String?, origin: RouteTestContext) : ManualTest(index, origin)
            class Combined(index: Int, origin: RouteTestContext) : ManualTest(index, origin)
            class RouteHealth(index: Int, origin: RouteTestContext) : ManualTest(index, origin)
        }
    }

    private val binding = DesignProxyBinding
        .inflate(context.layoutInflater, context.root, false)

    private val config = ProxyViewConfig(context, RouteGrid.preferred(uiStore.proxyLine))
    @Volatile private var searchQuery: String = ""
    private val refreshSearch = Runnable { requests.trySend(Request.Filter) }
    private val regionChipViews = mutableListOf<Pair<String, TextView>>()
    private var lastDisplayedRegion: String? = null
    private var availableRegionPatterns: Set<String>? = null
    private var regionNames: List<String>? = null
    private var regionCounts: Map<String, Int> = emptyMap()
    private var regionSheet: RouteRegionSheet? = null
    private var pendingLocate: Pair<Int, Long>? = null
    private val nodeShare = NodeShareInteraction()
    private var nodeActions: NodeActionsDialog? = null
    private var nodeShareConfirmation: androidx.appcompat.app.AlertDialog? = null
    private var nodeShareResult: NodeShareResultDialog? = null

    private val routingEntry = LocalPurposeEntryGate()

    private fun openLocalPurposeRoutes() {
        if (effectiveMode != TunnelState.Mode.Rule) return
        val ticket = routingEntry.request() ?: return
        updateRoutingEntryEnabled()
        if (requests.trySend(Request.OpenLocalPurposeRoutes(ticket)).isFailure) {
            finishLocalPurposeRequest(ticket)
            Toast.makeText(context, R.string.local_purpose_entry_unavailable, Toast.LENGTH_SHORT).show()
        }
    }

    fun isLocalPurposeRequestCurrent(ticket: LocalPurposeEntryGate.Ticket): Boolean =
        effectiveMode == TunnelState.Mode.Rule && routingEntry.isCurrent(ticket)

    fun finishLocalPurposeRequest(ticket: LocalPurposeEntryGate.Ticket) {
        routingEntry.complete(ticket)
        updateRoutingEntryEnabled()
    }

    fun invalidateLocalPurposeRequest() {
        routingEntry.invalidate()
        updateRoutingEntryEnabled()
    }

    private fun updateRoutingEntryEnabled() {
        binding.localPurposeQuick.isEnabled = effectiveMode == TunnelState.Mode.Rule && !routingEntry.pending
        binding.localPurposeQuick.alpha = if (routingEntry.pending) .65f else 1f
    }

    private val menu: ProxyMenu by lazy {
        ProxyMenu(
            context = context,
            uiStore = uiStore,
            requests = requests,
            changeColumns = ::changeColumns,
            actualColumns = {
                val res = context.resources
                RouteGrid.columns(config.proxyLine, binding.pagesView.width / res.displayMetrics.density - 24f,
                    res.configuration.fontScale)
            },
            canTest = { canActOnGroup(visibleGroup) && adapter.states.none { it.urlTesting } },
            checkRouteHealth = { startManualTest(Request.ManualTest.RouteHealth(visibleGroup, testOrigin())) },
            locateCurrent = { requestLocateCurrent() },
            selectedNode = { if (canBrowseGroup(visibleGroup) && pendingSelection == null)
                adapter.selectedNameAt(visibleGroup) else null },
            testCoverage = { coverageDetail() },
            restoreDefaultMode = { requestMode(null) },
            canRestoreDefaultMode = { overrideMode != null },
            subscriptionHints = { if (canBrowseGroup(visibleGroup)) adapter.subscriptionHintsAt(visibleGroup) else emptyList() },
        )
    }

    private val adapter: ProxyPageAdapter
        get() = binding.pagesView.adapter as? ProxyPageAdapter
            ?: throw IllegalStateException("ViewPager2 adapter not initialized")

    val visibleGroup: Int get() = binding.pagesView.currentItem
    var visibleEpoch: Long = 0L
        private set
    private var testScopeEpoch = 0L

    private fun testOrigin() = RouteTestContext(visibleEpoch, testScopeEpoch)

    fun invalidateManualTestContext() {
        testScopeEpoch++
        pendingLocate = null
    }

    fun isTestContextCurrent(test: Request.ManualTest): Boolean =
        test.origin.matches(visibleEpoch, testScopeEpoch) && canBrowseGroup(test.index)
    private val scope: RouteScope get() = when (effectiveMode) {
        TunnelState.Mode.Rule -> RouteScope.Rule
        TunnelState.Mode.Global -> RouteScope.Global
        TunnelState.Mode.Direct -> RouteScope.Direct
        TunnelState.Mode.Script -> RouteScope.Script
    }
    private val coverage = arrayOfNulls<NodeTestCoverage>(groupNames.size)
    private val fallbackCounts = IntArray(groupNames.size)
    private var pendingSelection: Triple<Int, Long, String>? = null

    // Detailed test scope is available in More, without a permanent status row.
    private fun coverageDetail(): String? {
        if (!canBrowseGroup(visibleGroup)) return null
        val stats = coverage.getOrNull(visibleGroup) ?: return null
        if (stats.total == 0) return null
        val detail = context.getString(R.string.node_test_coverage, stats.measured, stats.pending, stats.failed,
            stats.unsupported, stats.unavailable, stats.unknown)
        val fallback = fallbackCounts[visibleGroup].takeIf { it > 0 }
            ?.let { context.getString(R.string.node_coverage_http, it) }.orEmpty()
        return listOf(detail, fallback).filter { it.isNotBlank() }.joinToString(" · ")
    }

    private val retryingLoads = BooleanArray(groupNames.size)
    private val failedLoads = BooleanArray(groupNames.size)
    private var urlTesting: Boolean
        get() = adapter.states.getOrNull(binding.pagesView.currentItem)?.urlTesting ?: false
        set(value) {
            adapter.states.getOrNull(binding.pagesView.currentItem)?.urlTesting = value
        }

    private val chipSelectedTextColor = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val chipUnselectedTextColor = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)

    override val root: View = binding.root

    suspend fun updateGroup(
        position: Int,
        proxies: List<Proxy>,
        selectable: Boolean,
        parent: ProxyState,
        links: Map<String, ProxyState>,
        canPublish: () -> Boolean,
    ) {
        if (!adapter.updateAdapter(position, proxies, selectable, parent, links, canPublish)) return
        retryingLoads[position] = false
        failedLoads[position] = false
        var fallbackCount = 0
        coverage[position] = NodeTestCoverage.from(RouteNodePresentation.measurementRows(proxies).map {
            val display = RouteDisplayLatency.from(
                RouteLatencyLabel.from(it.isGroup, it.nodeDelay, it.nodeDelayKind, it.nodeTestState, it.type),
                it.nodeDelay, it.nodeFreshForMs, it.delay, it.routeFreshForMs, it.routeTestFailed
            )
            if (display.proxyMs != null) fallbackCount++
            display.direct
        })
        fallbackCounts[position] = fallbackCount
        if (position == visibleGroup) {
            val names = proxies.filter { RouteLatencyLabel.isRemote(it.isGroup, it.type) &&
                !RouteNodePresentation.isSubscriptionHint(it.name, false) }.map { it.name }.distinct().sorted()
            // Repeated latency refreshes do not reclassify or rebuild the region bar.
            if (regionNames != names) {
                val epoch = visibleEpoch
                val counts = withContext(Dispatchers.Default) { RouteRegionPreset.counts(names) }
                if (position != visibleGroup || epoch != visibleEpoch || !canPublish()) return
                regionNames = names
                regionCounts = counts
                val available = counts.keys
                val changed = availableRegionPatterns != available
                availableRegionPatterns = available
                if (uiStore.proxyRegionFilter.isNotEmpty() &&
                    !names.any(RouteRegionFilter(uiStore.proxyRegionFilter)::matches)) {
                    uiStore.proxyRegionFilter = ""
                    lastDisplayedRegion = null
                }
                if (changed) buildRegionChips()
                else updateRegionChipStyles()
                regionSheet?.takeIf { it.isShowing }?.update(regionChoices(), uiStore.proxyRegionFilter)
            }
        }
        filterGroup(position)
    }

    fun invalidateGroup(position: Int) {
        if (position !in groupNames.indices) return
        if (nodeShare.current?.target?.index == position) dismissNodeShare()
        adapter.invalidateGroup(position)
        if (position == visibleGroup) {
            pendingLocate = null
            invalidateRegionCatalog()
        }
        retryingLoads[position] = false
        failedLoads[position] = false
        coverage[position] = null
        fallbackCounts[position] = 0
        if (position == visibleGroup) {
            updateListHint(position)
        }
    }

    fun groupLoadFailed(position: Int) {
        retryingLoads[position] = false
        failedLoads[position] = true
        if (position == binding.pagesView.currentItem) updateListHint(position)
    }

    fun finishUrlTest(position: Int) {
        adapter.states.getOrNull(position)?.urlTesting = false
        adapter.setSingleNodeTesting(position, null)
        updateUrlTestButtonStatus()
    }

    suspend fun filterRoutes() {
        if (groupNames.isEmpty()) return
        // Only the visible group has a loaded snapshot; newly visited groups
        // apply the current search/region predicate before showing their rows.
        filterGroup(visibleGroup)
    }

    private suspend fun filterGroup(position: Int) {
        val query = searchQuery
        val pattern = uiStore.proxyRegionFilter
        val epoch = visibleEpoch
        adapter.filter(position, pattern, query, false) {
            if (pendingLocate == (position to epoch) && visibleGroup == position && visibleEpoch == epoch && canBrowseGroup(position)) {
                pendingLocate = null
                if (!adapter.scrollToSelected(position)) {
                    Toast.makeText(context, R.string.route_locate_unavailable, Toast.LENGTH_SHORT).show()
                }
            }
        } ?: return
        if (position == visibleGroup && epoch == visibleEpoch) {
            updateListHint(position)
        }
    }

    suspend fun requestRedrawVisible() {
        withContext(Dispatchers.Main) {
            adapter.requestRedrawVisible()
            renderCurrentRoute()
            if (groupNames.isNotEmpty() && adapter.hasSubscriptionHintsAt(visibleGroup)) requests.trySend(Request.Filter)
        }
    }

    suspend fun showModeSwitchTips() {
        withContext(Dispatchers.Main) {
            Toast.makeText(context, R.string.mode_switch_tips, Toast.LENGTH_LONG).show()
        }
    }

    init {
        binding.self = this
        binding.activityBarLayout.applyFrom(context)

        binding.menuView.setOnClickListener {
            menu.show()
        }

        binding.routeModeRule.setOnClickListener { requestMode(TunnelState.Mode.Rule) }
        binding.routeModeGlobal.setOnClickListener { requestMode(TunnelState.Mode.Global) }
        binding.chooseRoutePurpose.setOnClickListener {
            if (effectiveMode == TunnelState.Mode.Rule) requests.trySend(Request.ChoosePurpose)
        }

        binding.searchView.setOnClickListener {
            toggleSearchBar()
        }
        binding.regionFilterExpand.setOnClickListener { openRegionSheet() }
        binding.regionFilterClear.setOnClickListener { clearRouteFilters() }
        binding.localPurposeQuick.apply {
            val density = context.resources.displayMetrics.density
            val inset = (8f * density).toInt()
            // Deliberately style the action as a primary button, not a selected
            // region. The independent branching icon also distinguishes its role.
            background = InsetDrawable(routeChipBackground(true, neutralFill = false, radiusDp = 12f), 0, inset, 0, inset)
            setTextColor(chipSelectedTextColor)
            setCompoundDrawablesRelativeWithIntrinsicBounds(R.drawable.ic_local_purpose_entry, 0, 0, 0)
            TextViewCompat.setCompoundDrawableTintList(this, ColorStateList.valueOf(chipSelectedTextColor))
            compoundDrawablePadding = (4f * density).toInt()
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(
                    host: View, info: android.view.accessibility.AccessibilityNodeInfo,
                ) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.className = android.widget.Button::class.java.name
                }
            }
            setPaddingRelative((10f * density).toInt(), (8f * density).toInt(),
                (10f * density).toInt(), (8f * density).toInt())
            setOnClickListener { openLocalPurposeRoutes() }
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> updateRegionOverflow() }
        }
        // Compare against the full row minus fixed clear/routing targets,
        // *not* the current scrollbar width. The disclosure cannot create
        // its own overflow or oscillate as it becomes visible.
        binding.regionFilterRow.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            updateRegionOverflow()
        }
        binding.regionFilterContainer.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            updateRegionOverflow()
        }
        binding.regionFilterScroll.addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
            if (right - left != oldRight - oldLeft) {
                updateRegionOverflow()
                lastDisplayedRegion = null
                revealSelectedRegion()
            }
        }

        binding.searchClear.setOnClickListener {
            if (binding.searchInput.text.isNotEmpty()) {
                binding.searchInput.setText("")
            } else {
                hideSearchBar()
            }
        }

        binding.searchInput.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) {
                val next = s?.toString()?.trim().orEmpty()
                if (next != searchQuery) {
                    searchQuery = next
                    binding.searchInput.removeCallbacks(refreshSearch)
                    if (next.isEmpty()) refreshSearch.run()
                    else binding.searchInput.postDelayed(refreshSearch, 180L)
                }
            }
        })

        binding.searchInput.setOnEditorActionListener { view, actionId, _ ->
            if (actionId != EditorInfo.IME_ACTION_SEARCH) false else {
                val keyboard = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
                keyboard?.hideSoftInputFromWindow(view.windowToken, 0)
                true
            }
        }

        binding.filterResetButton.setOnClickListener {
            if (groupNames.isEmpty()) {
                if (effectiveMode != TunnelState.Mode.Direct && uiStore.proxyExcludeNotSelectable) {
                    uiStore.proxyExcludeNotSelectable = false
                    requests.trySend(Request.ReLaunch)
                }
            } else {
                val position = binding.pagesView.currentItem
                when (hintFor(position)) {
                    RouteListHint.NoMatches -> clearRouteFilters()
                    RouteListHint.Failed, RouteListHint.EmptyGroup -> {
                        retryingLoads[position] = true
                        failedLoads[position] = false
                        requests.trySend(Request.Reload(position))
                        updateListHint(position)
                    }
                    else -> Unit
                }
            }
        }

        buildRegionChips()

        if (groupNames.isEmpty()) {
            when {
                effectiveMode == TunnelState.Mode.Direct -> showListHint(R.string.route_direct_empty_here)
                uiStore.proxyExcludeNotSelectable ->
                    showListHint(R.string.route_groups_hidden, R.string.route_show_all_groups)
                else -> showListHint(R.string.route_no_groups)
            }
            binding.chooseRoutePurpose.visibility = View.GONE
            binding.searchView.visibility = View.GONE
            binding.urlTestView.visibility = View.GONE
            binding.tabLayoutView.visibility = View.GONE
            binding.regionFilterRow.visibility = View.GONE
            binding.elevationView.visibility = View.GONE
            binding.pagesView.visibility = View.GONE
        } else {
            val initialPosition = if (effectiveMode == TunnelState.Mode.Rule)
                initialRulePage() else scope.initialPage(groupNames, uiStore.proxyLastGroup)
            binding.pagesView.apply {
                adapter = ProxyPageAdapter(
                    surface,
                    config,
                    ::changeColumns,
                    List(groupNames.size) { index ->
                        ProxyAdapter(config,
                            clicked = { name ->
                                if (canSelect(index, name))
                                    requests.trySend(Request.Select(index, name, visibleEpoch))
                            },
                            actions = { proxy, testId -> openNodeActions(index, proxy, testId) },
                        )
                    }
                )
            }

            TabLayoutMediator(binding.tabLayoutView, binding.pagesView) { tab, index ->
                tab.text = groupNames[index]
            }.attach()

            // Set real saved group before registering reload callbacks, rather than
            // first querying the default page and then jumping to the target.
            if (initialPosition > 0 && initialPosition in groupNames.indices) {
                binding.pagesView.setCurrentItem(initialPosition, false)
            }
            var previousPage = binding.pagesView.currentItem
            binding.pagesView.registerOnPageChangeCallback(object : ViewPager2.OnPageChangeCallback() {
                override fun onPageSelected(position: Int) {
                    if (position != visibleGroup) return
                    if (position != previousPage) {
                        visibleEpoch++
                        pendingLocate = null
                        adapter.setSelectionPending(null, null)
                        invalidateRegionCatalog()
                        dismissNodeShare()
                        val old = previousPage
                        previousPage = position
                        invalidateGroup(old)
                    }
                    if (effectiveMode == TunnelState.Mode.Rule && groupNames[position] in manualGroups) uiStore.proxyLastGroup = groupNames[position]
                    updateRegionVisibility()
                    renderGroupButton()
                    requests.trySend(Request.Visit(position))
                    updateListHint(position)
                }
            })
            updateListHint(visibleGroup)
        }
        renderMode()
    }

    private fun changeColumns(columns: Int) {
        val next = RouteGrid.preferred(columns)
        if (next == config.proxyLine) return
        config.proxyLine = next
        uiStore.proxyLine = next
        if (groupNames.isNotEmpty()) adapter.refreshColumns()
    }

    private fun buildRegionChips() {
        val stored = uiStore.proxyRegionFilter
        val canonical = RouteRegionPreset.canonical(stored)
        if (stored != canonical) uiStore.proxyRegionFilter = canonical
        val container = binding.regionFilterContainer
        container.removeAllViews()
        regionChipViews.clear()
        lastDisplayedRegion = null

        val density = context.resources.displayMetrics.density
        val marginEnd = (4f * density).toInt()

        val available = availableRegionPatterns.orEmpty()
        val labels = regionChoices().map { it.pattern to it.label }
        for ((pattern, label) in labels.filter { it.first in available }) {
            val chip = TextView(context).apply {
                text = label
                contentDescription = context.getString(R.string.route_region_filter_option, text)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                // The visual pill is 32dp tall at normal font scale, while
                // the touch target remains 48dp and grows with larger fonts.
                minimumHeight = (48f * density).toInt()
                minimumWidth = (56f * density).toInt()
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                includeFontPadding = false
                gravity = Gravity.CENTER
                isClickable = true
                isFocusable = true
                layoutParams = LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT
                ).apply {
                    this.marginEnd = marginEnd
                }
                setOnClickListener { chooseRegion(pattern) }
            }
            regionChipViews.add(pattern to chip)
            container.addView(chip)
        }

        updateRegionChipStyles()
    }

    private fun regionChoices(): List<RouteRegionSheet.Choice> {
        val locale = androidx.core.os.ConfigurationCompat.getLocales(context.resources.configuration)[0]
            ?: java.util.Locale.getDefault()
        val labels = ProxyMenu.REGION_PRESETS.associate { it.pattern to context.getString(it.labelResId) }
        return regionCounts.mapNotNull { (pattern, count) ->
            val label = labels[pattern] ?: RouteRegionPreset.flagCountry(pattern, locale)
            label?.let { RouteRegionSheet.Choice(pattern, it, count) }
        }
    }

    private fun chooseRegion(pattern: String) {
        if (!canBrowseGroup(visibleGroup) || pattern !in availableRegionPatterns.orEmpty()) return
        if (uiStore.proxyRegionFilter == pattern) return
        binding.searchInput.removeCallbacks(refreshSearch)
        uiStore.proxyRegionFilter = pattern
        updateRegionChipStyles()
        requests.trySend(Request.Filter)
    }

    private fun openRegionSheet() {
        if (binding.regionFilterExpand.visibility != View.VISIBLE || !canBrowseGroup(visibleGroup) ||
            regionSheet?.isShowing == true) return
        val initial = regionChoices()
        if (initial.size <= 1) return
        val epoch = visibleEpoch
        val index = visibleGroup
        regionSheet = RouteRegionSheet(context) { pattern ->
            if (index == visibleGroup && epoch == visibleEpoch) chooseRegion(pattern)
        }.also { it.show(initial, uiStore.proxyRegionFilter) }
    }

    private fun invalidateRegionCatalog() {
        regionSheet?.dismiss()
        regionSheet = null
        availableRegionPatterns = null
        regionNames = null
        regionCounts = emptyMap()
        updateRegionChipStyles()
    }

    private fun updateRegionOverflow() {
        val row = binding.regionFilterRow
        val expand = binding.regionFilterExpand
        val clear = binding.regionFilterClear
        val routing = binding.localPurposeQuick
        fun occupied(view: View): Int {
            if (view.visibility != View.VISIBLE) return 0
            val margins = view.layoutParams as? LinearLayout.LayoutParams
            return maxOf(view.measuredWidth, view.minimumWidth, margins?.width?.coerceAtLeast(0) ?: 0) +
                (margins?.marginStart ?: 0) + (margins?.marginEnd ?: 0)
        }
        val show = row.visibility == View.VISIBLE && binding.regionFilterScroll.visibility == View.VISIBLE &&
            RegionSheetLayout.needsDisclosure(binding.regionFilterContainer.width,
                row.width - row.paddingLeft - row.paddingRight, occupied(clear) + occupied(routing))
        val desired = if (show) View.VISIBLE else View.GONE
        if (expand.visibility != desired) {
            expand.visibility = desired
            lastDisplayedRegion = null
            // Reveal against the final viewport with the disclosure installed.
            binding.regionFilterScroll.doOnLayout { revealSelectedRegion() }
        }
    }

    // Round clipped ripple for every chip: immediate touch feedback without optimistic mode changes.
    private fun routeChipBackground(selected: Boolean, neutralFill: Boolean, radiusDp: Float = 24f): Drawable {
        val radius = radiusDp * context.resources.displayMetrics.density
        fun shape(color: Int) = GradientDrawable().apply {
            cornerRadius = radius
            setColor(color)
        }
        val fg = if (selected) chipSelectedTextColor else chipUnselectedTextColor
        val content = when {
            selected -> context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
            neutralFill -> context.resolveThemedColor(R.attr.colorSubtlePill)
            else -> Color.TRANSPARENT
        }
        return RippleDrawable(ColorStateList.valueOf((fg and 0x00ffffff) or 0x26000000),
            shape(content), shape(Color.WHITE))
    }

    private fun updateRegionChipStyles() {
        val density = context.resources.displayMetrics.density
        val inset = (8f * density).toInt()
        val horizontal = (10f * density).toInt()
        val vertical = (11f * density).toInt()
        val activePattern = uiStore.proxyRegionFilter
        for ((pattern, chip) in regionChipViews) {
            chip.visibility = if (pattern in (availableRegionPatterns ?: emptySet())) View.VISIBLE else View.GONE
            val selected = pattern == activePattern
            // Layout and text width stay stable when the selection changes.
            // Fresh chips have no cached style; unchanged chips need no new drawable.
            if (chip.tag == selected) continue
            chip.tag = selected
            chip.isSelected = selected
            chip.background = InsetDrawable(
                routeChipBackground(selected, neutralFill = true, radiusDp = 16f),
                0, inset, 0, inset
            )
            // A drawable may supply its own padding; restore the intended layout.
            chip.setPadding(horizontal, vertical, horizontal, vertical)
            chip.setTextColor(if (selected) chipSelectedTextColor else chipUnselectedTextColor)
            androidx.core.view.ViewCompat.setStateDescription(chip, context.getString(
                if (selected) R.string.home_mode_selected else R.string.home_mode_not_selected
            ))
            chip.invalidate()
        }
        // Apply visibility after updating children, then reveal the selected
        // option only when its identity or the available region list changes.
        updateRegionVisibility()
    }

    private fun updateRegionVisibility() {
        val show = scope.allows(groupNames.getOrNull(visibleGroup)) &&
            availableRegionPatterns?.any { it.isNotEmpty() } == true
        val showRouting = effectiveMode == TunnelState.Mode.Rule
        binding.localPurposeQuick.visibility = if (showRouting) View.VISIBLE else View.GONE
        updateRoutingEntryEnabled()
        // A subscription without named regions still has a rule-management entry.
        // INVISIBLE retains the weighted spacer so the entry stays at the end.
        binding.regionFilterScroll.visibility = if (show) View.VISIBLE else View.INVISIBLE
        binding.regionFilterRow.visibility = if (show || showRouting) View.VISIBLE else View.GONE
        // All resets only the region and preserves the user's text search.
        // The separate close target clears both filters with one tap.
        binding.regionFilterClear.visibility = if (show && uiStore.proxyRegionFilter.isNotEmpty()) View.VISIBLE else View.GONE
        if (!show) {
            lastDisplayedRegion = null
            regionSheet?.dismiss()
            regionSheet = null
            binding.regionFilterExpand.visibility = View.GONE
        } else binding.regionFilterRow.doOnLayout {
            updateRegionOverflow()
            revealSelectedRegion()
        }
    }

    private fun revealSelectedRegion() {
        val scroll = binding.regionFilterScroll
        if (binding.regionFilterRow.visibility != View.VISIBLE || scroll.width == 0) return
        val pattern = uiStore.proxyRegionFilter
        if (lastDisplayedRegion == pattern) return
        val chip = regionChipViews.firstOrNull { it.first == pattern }?.second ?: return
        scroll.doOnLayout {
            if (binding.regionFilterRow.visibility != View.VISIBLE || uiStore.proxyRegionFilter != pattern || chip.parent == null) return@doOnLayout
            lastDisplayedRegion = pattern
            val left = scroll.scrollX + scroll.paddingLeft
            val right = scroll.scrollX + scroll.width - scroll.paddingRight
            // Chip's parent is the only child of this horizontal view.
            val childOffset = binding.regionFilterContainer.left
            val chipLeft = childOffset + chip.left
            val chipRight = childOffset + chip.right
            val target = when {
                chipLeft < left -> chipLeft - scroll.paddingLeft
                chipRight > right -> chipRight - scroll.width + scroll.paddingRight
                else -> scroll.scrollX
            }
            if (target != scroll.scrollX) scroll.scrollTo(target.coerceAtLeast(0), 0)
        }
    }

    fun showSelectionPending(index: Int?, epoch: Long = visibleEpoch, name: String? = null) {
        pendingSelection = if (index != null && name != null) Triple(index, epoch, name) else null
        if (groupNames.isNotEmpty()) adapter.setSelectionPending(index?.takeIf { epoch == visibleEpoch }, name)
        renderCurrentRoute()
    }

    // Keep the actual selected check mark until the engine confirms the write.
    // The pending label acknowledges the tap without pretending it has succeeded.
    private fun renderCurrentRoute() {
        val browse = scope.allows(groupNames.getOrNull(visibleGroup))
        val requested = pendingSelection?.takeIf { (index, epoch, _) ->
            browse && index == visibleGroup && epoch == visibleEpoch
        }?.third
        // The steady state is conveyed by the check on the selected node card.
        // Only show the short-lived pending feedback; global mode needs no empty card.
        binding.currentRoute.visibility = if (requested != null) View.VISIBLE else View.GONE
        binding.routeSelectionPanel.visibility = if (browse &&
            (binding.chooseRoutePurpose.visibility == View.VISIBLE ||
                binding.tabLayoutView.visibility == View.VISIBLE || requested != null))
            View.VISIBLE else View.GONE
        if (requested != null) binding.currentRoute.text = context.getString(R.string.route_selection_pending, requested)
    }

    private fun toggleSearchBar() {
        if (binding.searchBar.visibility == View.VISIBLE) {
            hideSearchBar()
        } else {
            binding.searchBar.visibility = View.VISIBLE
            binding.routeModeSummary.visibility = View.GONE
            updateRegionVisibility()
            renderCurrentRoute()
            binding.searchInput.requestFocus()
            val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.showSoftInput(binding.searchInput, InputMethodManager.SHOW_IMPLICIT)
        }
    }

    private fun hideSearchBar() {
        if (binding.searchInput.text.isNotEmpty()) binding.searchInput.setText("")
        binding.searchBar.visibility = View.GONE
        updateModeSummaryVisibility()
        updateRegionVisibility()
        renderCurrentRoute()
        binding.searchInput.clearFocus()
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.hideSoftInputFromWindow(binding.searchInput.windowToken, 0)
    }

    private fun clearRouteFilters() {
        binding.searchInput.removeCallbacks(refreshSearch)
        searchQuery = ""
        hideSearchBar()
        uiStore.proxyRegionFilter = ""
        updateRegionChipStyles()
        requests.trySend(Request.Filter)
    }

    private fun hintFor(position: Int) = if (retryingLoads[position]) RouteListHint.Loading else RouteListHint.from(
        adapter.sourceCountAt(position), adapter.itemCountAt(position), failedLoads[position],
        uiStore.proxyRegionFilter.isNotEmpty() || searchQuery.isNotEmpty()
    )

    private fun updateListHint(position: Int) {
        renderCurrentRoute()
        if (!scope.allows(groupNames.getOrNull(position))) return
        when (hintFor(position)) {
            RouteListHint.Loading -> showListHint(R.string.loading)
            RouteListHint.Failed -> showListHint(R.string.route_load_failed, R.string.retry)
            RouteListHint.EmptyGroup -> showListHint(R.string.route_group_empty, R.string.retry)
            RouteListHint.NoMatches -> {
                val region = regionChoices().firstOrNull {
                    it.pattern.isNotEmpty() && it.pattern == uiStore.proxyRegionFilter
                }
                val message = if (region != null && searchQuery.isEmpty())
                    context.getString(R.string.route_region_no_matches, region.label) else null
                showListHint(R.string.proxy_filter_empty, R.string.proxy_clear_filter, message)
            }
            RouteListHint.None -> showListHint(null)
        }
        updateUrlTestButtonStatus()
    }

    // Overlay just the message/action: the pager underneath must still accept swipes.
    private fun showListHint(message: Int?, action: Int? = null, messageText: String? = null) {
        binding.filterEmptyView.visibility = if (message == null) View.GONE else View.VISIBLE
        if (message != null) {
            if (messageText != null) binding.routeListMessage.text = messageText
            else binding.routeListMessage.setText(message)
        }
        binding.filterResetButton.visibility = if (action == null) View.GONE else View.VISIBLE
        if (action != null) binding.filterResetButton.setText(action)
    }

    private fun renderGroupButton() {
        val group = groupNames.getOrNull(visibleGroup)
        if (group == null) {
            binding.chooseRoutePurpose.visibility = View.GONE
            return
        }
        binding.chooseRoutePurpose.text = group
        binding.chooseRoutePurpose.visibility = if (effectiveMode == TunnelState.Mode.Rule &&
            RouteScope.Rule.ruleNavigationChoices(groupNames, manualGroups, visibleGroup).size > 1) View.VISIBLE else View.GONE
        binding.chooseRoutePurpose.contentDescription = context.getString(R.string.route_group_button_description, group)
    }

    private fun initialRulePage(): Int =
        RouteScope.Rule.preferredRulePage(groupNames, manualGroups, uiStore.proxyLastGroup)

    fun showPurposes(selectable: Set<String>) {
        if (effectiveMode != TunnelState.Mode.Rule) return
        val choices = RouteScope.Rule.ruleNavigationChoices(groupNames, selectable, visibleGroup)
        if (choices.size <= 1) return
        showRoutePurposePicker(context, choices.map { groupNames[it] }, selectable, choices.indexOf(visibleGroup)) { index ->
            val target = choices.getOrNull(index) ?: return@showRoutePurposePicker
            if (effectiveMode == TunnelState.Mode.Rule) binding.pagesView.setCurrentItem(target, false)
        }
    }

    private fun requestMode(mode: TunnelState.Mode?) {
        if (mode == overrideMode || (overrideMode == null && mode == effectiveMode)) return
        requests.trySend(Request.PatchMode(mode))
    }

    fun modeApplied(confirmedOverride: TunnelState.Mode?, confirmedEffective: TunnelState.Mode) {
        val previousScope = scope
        if (effectiveMode != confirmedEffective) {
            dismissNodeShare()
            invalidateLocalPurposeRequest()
        }
        overrideMode = confirmedOverride
        effectiveMode = confirmedEffective
        val target = if (effectiveMode == TunnelState.Mode.Rule && previousScope != RouteScope.Rule)
            initialRulePage() else scope.pageAfterTransition(previousScope, groupNames, visibleGroup, uiStore.proxyLastGroup)
        if (target >= 0 && target != visibleGroup) binding.pagesView.setCurrentItem(target, false)
        renderMode()
    }

    private fun updateModeSummaryVisibility() {
        val mismatch = overrideMode != null && overrideMode != effectiveMode
        val ordinaryMode = effectiveMode == TunnelState.Mode.Rule ||
            (effectiveMode == TunnelState.Mode.Global && "GLOBAL" in groupNames)
        binding.routeModeSummary.visibility =
            if (binding.searchBar.visibility != View.VISIBLE && (mismatch || !ordinaryMode)) View.VISIBLE else View.GONE
    }

    private fun renderMode() {
        val rule = effectiveMode == TunnelState.Mode.Rule
        val global = effectiveMode == TunnelState.Mode.Global
        fun style(button: android.widget.Button, selected: Boolean) {
            button.isSelected = selected
            androidx.core.view.ViewCompat.setStateDescription(button, context.getString(
                if (selected) R.string.home_mode_selected else R.string.home_mode_not_selected
            ))
            androidx.core.view.ViewCompat.setBackgroundTintList(button, null)
            val density = context.resources.displayMetrics.density
            val inset = (7f * density).toInt()
            // The painted segment is compact while the actual button remains
            // 48dp high (and expands for wrapped large-font labels).
            button.background = InsetDrawable(routeChipBackground(selected, neutralFill = false, radiusDp = 17f),
                0, inset, 0, inset)
            button.setPaddingRelative((6f * density).toInt(), (10f * density).toInt(),
                (6f * density).toInt(), (10f * density).toInt())
            button.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            button.setTextColor(if (selected) chipSelectedTextColor else chipUnselectedTextColor)
        }
        style(binding.routeModeRule, rule)
        style(binding.routeModeGlobal, global)
        val note = context.getString(when (effectiveMode) {
            TunnelState.Mode.Rule -> R.string.route_mode_rule_note
            TunnelState.Mode.Global -> if ("GLOBAL" in groupNames) R.string.route_mode_global_note
                else R.string.route_global_unavailable
            TunnelState.Mode.Direct -> R.string.route_mode_direct_note
            TunnelState.Mode.Script -> R.string.route_mode_script_note
        })
        fun label(mode: TunnelState.Mode) = context.getString(when (mode) {
            TunnelState.Mode.Global -> R.string.route_mode_global_label
            TunnelState.Mode.Rule -> R.string.route_mode_rule_label
            TunnelState.Mode.Direct -> R.string.direct_mode
            TunnelState.Mode.Script -> R.string.route_script
        })
        val preferred = overrideMode
        binding.routeModeSummary.text = if (preferred != null && preferred != effectiveMode)
            context.getString(R.string.route_mode_readback, label(effectiveMode), label(preferred)) else note
        updateModeSummaryVisibility()
        binding.chooseRoutePurpose.visibility = if (rule && groupNames.isNotEmpty()) View.VISIBLE else View.GONE
        // GLOBAL is returned explicitly by the core. Never silently edit a lookalike/fallback group.
        // Rule mode uses one descriptive chooser, not a horizontal strip of half-visible groups.
        binding.tabLayoutView.visibility = if (effectiveMode == TunnelState.Mode.Script && groupNames.isNotEmpty()) View.VISIBLE else View.GONE
        renderGroupButton()
        // Group navigation is explicit in Rule mode, avoiding accidental group switches during list gestures.
        binding.pagesView.isUserInputEnabled = effectiveMode == TunnelState.Mode.Script
        val canBrowse = scope.initialPage(groupNames, uiStore.proxyLastGroup) >= 0
        renderCurrentRoute()
        binding.pagesView.visibility = if (canBrowse) View.VISIBLE else View.GONE
        binding.searchView.visibility = if (canBrowse) View.VISIBLE else View.GONE
        binding.urlTestLayout.visibility = if (canBrowse) View.VISIBLE else View.GONE
        if (!canBrowse) {
            if (binding.searchBar.visibility == View.VISIBLE) hideSearchBar()
            binding.currentRoute.visibility = View.GONE
            updateRegionVisibility()
        }
        if (effectiveMode == TunnelState.Mode.Direct) showListHint(R.string.route_direct_empty_here)
        else if (global && !canBrowse) showListHint(R.string.route_global_unavailable)
        else if (groupNames.isEmpty() && uiStore.proxyExcludeNotSelectable)
            showListHint(R.string.route_groups_hidden, R.string.route_show_all_groups)
        else if (groupNames.isEmpty()) showListHint(R.string.route_no_groups)
        else if (canBrowse) {
            // Mode changes need not change the page. Restore controls and replace any
            // previous direct/unavailable hint even when onPageSelected never runs.
            updateRegionVisibility()
            updateListHint(visibleGroup)
        }
    }

    // Recheck queued taps against the latest scope and data when the activity consumes them.
    // A profile/mode event can be processed after the tap but before the Binder call.
    fun canBrowseGroup(index: Int): Boolean =
        index == visibleGroup && scope.allows(groupNames.getOrNull(index))

    fun canActOnGroup(index: Int): Boolean = canBrowseGroup(index) && adapter.sourceCountAt(index) > 0

    fun canSelect(index: Int, name: String): Boolean =
        canActOnGroup(index) && adapter.canSelectMember(index, name)

    fun dismissNodeShare() {
        regionSheet?.dismiss()
        regionSheet = null
        nodeShare.cancel()
        val confirmation = nodeShareConfirmation
        nodeShareConfirmation = null
        confirmation?.dismiss()
        val actions = nodeActions
        nodeActions = null
        actions?.dismiss()
        val result = nodeShareResult
        nodeShareResult = null
        result?.dismiss()
    }

    fun isNodeActionCurrent(session: NodeShareInteraction.Session): Boolean {
        val target = session.target
        return nodeShare.isCurrent(session) && nodeActions?.isShowing == true &&
            target.pageEpoch == visibleEpoch && canActOnGroup(target.index) && adapter.canActOnNode(target)
    }

    private fun openNodeActions(index: Int, proxy: Proxy, testId: String) {
        if (!canActOnGroup(index)) return
        val target = NodeShareInteraction.Target(index, visibleEpoch, proxy.name, proxy.nodeShareId, testId)
        if (!adapter.canActOnNode(target)) return
        dismissNodeShare()
        val session = nodeShare.begin(target)
        nodeActions = NodeActionsDialog(context, proxy.title.ifBlank { proxy.name }, target.testId.isNotEmpty(),
            latencyDetails = describeRouteLatency(context, proxy).text(),
            speedTest = {
                if (isNodeActionCurrent(session)) {
                    dismissNodeShare()
                    if (target.testId.isNotEmpty()) startManualTest(Request.ManualTest.Direct(index, target.testId, testOrigin()))
                    else requestFallbackGroupTest(index)
                }
            },
            share = { confirmNodeShare(session) },
            onDismiss = {
                if (nodeShare.isCurrent(session)) {
                    nodeShare.cancel(session)
                    nodeActions = null
                    nodeShareConfirmation?.dismiss()
                    nodeShareConfirmation = null
                }
            },
        ).also { it.show() }
        if (target.shareId.isEmpty()) {
            nodeShare.resolve(session, "")
            nodeActions?.capability(false)
        } else requests.trySend(Request.QueryNodeShare(session))
    }

    fun showNodeShareCapability(session: NodeShareInteraction.Session, ticket: String) {
        if (!isNodeActionCurrent(session)) return
        if (nodeShare.resolve(session, ticket)) nodeActions?.capability(nodeShare.canShare(session))
    }

    private fun confirmNodeShare(session: NodeShareInteraction.Session) {
        if (!isNodeActionCurrent(session) || !nodeShare.canShare(session) || nodeShareConfirmation?.isShowing == true) return
        val confirmation = androidx.appcompat.app.AlertDialog.Builder(context)
            .setTitle(R.string.node_share_confirm_title)
            .setMessage(R.string.node_share_confirm_note)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.node_share_generate) { _, _ ->
                if (!isNodeActionCurrent(session)) return@setPositiveButton
                val ticket = nodeShare.confirm(session) ?: return@setPositiveButton
                nodeActions?.exporting()
                requests.trySend(Request.ExportNodeShare(session, ticket))
            }.create()
        nodeShareConfirmation = confirmation
        confirmation.setOnDismissListener {
            if (nodeShareConfirmation === confirmation) nodeShareConfirmation = null
        }
        confirmation.show()
    }

    fun canExportNodeShare(session: NodeShareInteraction.Session): Boolean =
        isNodeActionCurrent(session) && nodeShare.canReveal(session)

    fun showNodeShareResult(session: NodeShareInteraction.Session, uri: String?) {
        if (!canExportNodeShare(session)) return
        if (uri == null || !NodeShareUri.valid(uri)) {
            nodeShare.fail(session)
            nodeActions?.failed()
            return
        }
        // Credentials cannot outlive a result dialog, survive page/profile changes,
        // or be sent/copied unless the person presses its explicit action.
        dismissNodeShare()
        lateinit var result: NodeShareResultDialog
        result = NodeShareResultDialog(context, uri) {
            if (nodeShareResult === result) nodeShareResult = null
        }
        nodeShareResult = result
        result.show()
    }

    private fun requestFallbackGroupTest(index: Int) {
        if (!canActOnGroup(index) || adapter.states.any { it.urlTesting }) return
        val origin = testOrigin()
        androidx.appcompat.app.AlertDialog.Builder(context)
            .setTitle(R.string.route_url_health_label)
            .setMessage(R.string.route_url_health_confirm)
            .setPositiveButton(android.R.string.ok) { _, _ ->
                startManualTest(Request.ManualTest.RouteHealth(index, origin))
            }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    // The lightning action is one explicit test. Measure endpoints first and
    // supplement uncovered nodes with the disclosed shared-provider proxy check.
    fun requestQuickTest() {
        val index = visibleGroup
        if (!canActOnGroup(index) || adapter.states.any { it.urlTesting }) return
        val stats = coverage.getOrNull(index) ?: return
        if (stats.total == 0) {
            Toast.makeText(context, R.string.node_test_no_targets_hint, Toast.LENGTH_LONG).show()
            return
        }
        startManualTest(Request.ManualTest.Combined(index, testOrigin()))
    }

    private fun startManualTest(test: Request.ManualTest) {
        if (!isTestContextCurrent(test) || !canActOnGroup(test.index) || adapter.states.any { it.urlTesting }) return
        if (test is Request.ManualTest.Direct) {
            val stats = coverage.getOrNull(test.index)
            if (test.nodeId.isNullOrEmpty() && stats?.canProbe != true) {
                val hint = if (stats != null && stats.unavailable > 0) R.string.node_test_unavailable_hint
                    else R.string.node_test_no_targets_hint
                Toast.makeText(context, hint, Toast.LENGTH_LONG).show()
                return
            }
        }
        urlTesting = true
        if (requests.trySend(test).isFailure) urlTesting = false
        else adapter.setSingleNodeTesting(test.index, (test as? Request.ManualTest.Direct)?.nodeId)
        updateUrlTestButtonStatus()
    }

    fun requestLocateCurrent() {
        val position = visibleGroup
        if (adapter.scrollToSelected(position)) return
        if (adapter.hasSelectionAt(position) && (searchQuery.isNotEmpty() || uiStore.proxyRegionFilter.isNotEmpty())) {
            pendingLocate = position to visibleEpoch
            clearRouteFilters()
            return
        }
        Toast.makeText(context, R.string.route_locate_unavailable, Toast.LENGTH_SHORT).show()
    }

    private fun updateUrlTestButtonStatus() {
        if (urlTesting) {
            binding.urlTestView.visibility = View.GONE
            binding.urlTestProgressView.visibility = View.VISIBLE
        } else {
            binding.urlTestView.isEnabled = adapter.sourceCountAt(visibleGroup) > 0 && adapter.states.none { it.urlTesting }
            binding.urlTestView.alpha = if (binding.urlTestView.isEnabled) 1f else 0.38f
            binding.urlTestView.visibility = View.VISIBLE
            binding.urlTestProgressView.visibility = View.GONE
        }
    }
}
