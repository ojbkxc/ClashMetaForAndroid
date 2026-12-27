package com.github.kr328.clash.design

import android.content.Context
import android.content.res.ColorStateList
import android.text.Editable
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.viewpager2.widget.ViewPager2
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.design.adapter.ProxyAdapter
import com.github.kr328.clash.design.adapter.ProxyPageAdapter
import com.github.kr328.clash.design.component.ProxyMenu
import com.github.kr328.clash.design.component.ProxyViewConfig
import com.github.kr328.clash.design.databinding.DesignProxyBinding
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.model.RouteListHint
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
    overrideMode: TunnelState.Mode?,
    private val groupNames: List<String>,
    private val uiStore: UiStore,
) : Design<ProxyDesign.Request>(context) {
    sealed class Request {
        object ReloadAll : Request()
        object RefreshNetwork : Request()
        object Filter : Request()
        object ReLaunch : Request()

        data class PatchMode(val mode: TunnelState.Mode?) : Request()
        data class Reload(val index: Int) : Request()
        data class Select(val index: Int, val name: String) : Request()
        sealed class ManualTest(val index: Int) : Request() {
            class Direct(index: Int, val nodeId: String?) : ManualTest(index)
            class RouteHealth(index: Int) : ManualTest(index)
        }
    }

    private val binding = DesignProxyBinding
        .inflate(context.layoutInflater, context.root, false)

    private var config = ProxyViewConfig(context, uiStore.proxyLine)
    @Volatile private var searchQuery: String = ""
    private val refreshSearch = Runnable { requests.trySend(Request.Filter) }
    private val regionChipViews = mutableListOf<Pair<String, TextView>>()

    private val menu: ProxyMenu by lazy {
        ProxyMenu(
            context = context,
            mode = overrideMode,
            uiStore = uiStore,
            requests = requests,
            updateConfig = {
                config.proxyLine = uiStore.proxyLine
                if (groupNames.isNotEmpty()) adapter.refreshColumns()
            },
            testNodes = { requestDirectTest() },
            canTest = { groupNames.isNotEmpty() && adapter.states.none { it.urlTesting } },
            checkRouteHealth = { startManualTest(Request.ManualTest.RouteHealth(visibleGroup)) },
            onRegionFilterChanged = {
                updateRegionChipStyles()
                binding.searchInput.removeCallbacks(refreshSearch)
                refreshSearch.run()
            },
        )
    }

    private val adapter: ProxyPageAdapter
        get() = binding.pagesView.adapter as? ProxyPageAdapter
            ?: throw IllegalStateException("ViewPager2 adapter not initialized")

    val visibleGroup: Int get() = binding.pagesView.currentItem
    private val coverage = arrayOfNulls<NodeTestCoverage>(groupNames.size)

    private fun renderCoverage() {
        val stats = coverage.getOrNull(visibleGroup)
        binding.nodeTestCoverage.visibility = if (stats == null || stats.total == 0) View.GONE else View.VISIBLE
        if (stats != null) binding.nodeTestCoverage.text = context.getString(
            R.string.node_test_coverage, stats.measured, stats.pending, stats.failed, stats.unsupported
        )
    }

    private val retryingLoads = BooleanArray(groupNames.size)
    private val failedLoads = BooleanArray(groupNames.size)
    private var horizontalScrolling = false
    private val verticalBottomScrolled: Boolean
        get() = adapter.states.getOrNull(binding.pagesView.currentItem)?.bottom ?: false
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
        links: Map<String, ProxyState>
    ) {
        retryingLoads[position] = false
        failedLoads[position] = false
        coverage[position] = NodeTestCoverage.from(proxies.asSequence().filterNot { it.isGroup }.map { it.nodeTestState })
        if (position == visibleGroup) renderCoverage()
        adapter.updateAdapter(position, proxies, selectable, parent, links)
        filterGroup(position)
    }

    fun invalidateGroup(position: Int) {
        if (position !in groupNames.indices) return
        adapter.invalidateGroup(position)
        coverage[position] = null
        if (position == visibleGroup) {
            renderCoverage()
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
        if (position == binding.pagesView.currentItem) updateUrlTestButtonStatus()
    }

    suspend fun filterRoutes() {
        if (groupNames.isEmpty()) return
        val current = binding.pagesView.currentItem
        filterGroup(current)
        for (index in groupNames.indices) {
            if (index != current) filterGroup(index)
        }
    }

    private suspend fun filterGroup(position: Int) {
        val query = searchQuery
        val pattern = uiStore.proxyRegionFilter
        adapter.filter(position, pattern, query) ?: return
        if (position == binding.pagesView.currentItem) updateListHint(position)
    }

    suspend fun requestRedrawVisible() {
        withContext(Dispatchers.Main) {
            adapter.requestRedrawVisible()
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

        binding.searchView.setOnClickListener {
            toggleSearchBar()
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
                if (overrideMode != TunnelState.Mode.Direct && uiStore.proxyExcludeNotSelectable) {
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
                overrideMode == TunnelState.Mode.Direct -> showListHint(R.string.route_direct_mode_empty)
                uiStore.proxyExcludeNotSelectable ->
                    showListHint(R.string.route_groups_hidden, R.string.route_show_all_groups)
                else -> showListHint(R.string.route_no_groups)
            }
            binding.searchView.visibility = View.GONE
            binding.urlTestView.visibility = View.GONE
            binding.tabLayoutView.visibility = View.GONE
            binding.regionFilterScroll.visibility = View.GONE
            binding.elevationView.visibility = View.GONE
            binding.pagesView.visibility = View.GONE
            binding.locateFloatView.visibility = View.GONE
        } else {
            binding.locateFloatView.supportImageTintList = ColorStateList.valueOf(
                context.resolveThemedColor(R.attr.colorPrimaryButtonText)
            )

            val initialPosition = groupNames.indexOf(uiStore.proxyLastGroup)
            binding.pagesView.apply {
                adapter = ProxyPageAdapter(
                    surface,
                    config,
                    List(groupNames.size) { index ->
                        ProxyAdapter(config,
                            clicked = { name -> requests.trySend(Request.Select(index, name)) },
                            retest = { id -> if (index == visibleGroup) startManualTest(Request.ManualTest.Direct(index, id)) },
                        )
                    }
                ) {
                    if (it == currentItem) {
                        updateUrlTestButtonStatus()
                    }
                }

                registerOnPageChangeCallback(object : ViewPager2.OnPageChangeCallback() {
                    override fun onPageScrollStateChanged(state: Int) {
                        horizontalScrolling = state != ViewPager2.SCROLL_STATE_IDLE
                        updateUrlTestButtonStatus()
                    }

                    override fun onPageSelected(position: Int) {
                        uiStore.proxyLastGroup = groupNames[position]
                        renderCoverage()
                        requests.trySend(Request.Reload(position))
                        updateListHint(position)
                    }
                })
            }

            updateListHint(binding.pagesView.currentItem)

            TabLayoutMediator(binding.tabLayoutView, binding.pagesView) { tab, index ->
                tab.text = groupNames[index]
            }.attach()

            binding.pagesView.post {
                if (initialPosition > 0) {
                    binding.pagesView.setCurrentItem(initialPosition, false)
                }
            }
        }
    }

    private fun buildRegionChips() {
        val container = binding.regionFilterContainer
        container.removeAllViews()
        regionChipViews.clear()

        val density = context.resources.displayMetrics.density
        val padH = (14f * density).toInt()
        val padV = (9f * density).toInt()
        val marginEnd = (8f * density).toInt()

        for (preset in ProxyMenu.REGION_PRESETS) {
            val chip = TextView(context).apply {
                text = context.getString(preset.labelResId)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
                setPadding(padH, padV, padH, padV)
                minimumHeight = (48f * density).toInt()
                gravity = Gravity.CENTER
                isClickable = true
                isFocusable = true
                layoutParams = LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT
                ).apply {
                    this.marginEnd = marginEnd
                }
                setOnClickListener {
                    if (uiStore.proxyRegionFilter == preset.pattern) return@setOnClickListener
                    binding.searchInput.removeCallbacks(refreshSearch)
                    uiStore.proxyRegionFilter = preset.pattern
                    updateRegionChipStyles()
                    requests.trySend(Request.Filter)
                }
            }
            regionChipViews.add(preset.pattern to chip)
            container.addView(chip)
        }

        updateRegionChipStyles()
    }

    private fun updateRegionChipStyles() {
        val activePattern = uiStore.proxyRegionFilter
        for ((pattern, chip) in regionChipViews) {
            val selected = pattern == activePattern
            chip.isSelected = selected
            chip.setBackgroundResource(
                if (selected) R.drawable.bg_chip_selected else R.drawable.bg_chip_unselected
            )
            chip.setTextColor(if (selected) chipSelectedTextColor else chipUnselectedTextColor)
            chip.paint.isFakeBoldText = selected
            chip.invalidate()
        }
    }

    private fun toggleSearchBar() {
        if (binding.searchBar.visibility == View.VISIBLE) {
            hideSearchBar()
        } else {
            binding.searchBar.visibility = View.VISIBLE
            binding.searchInput.requestFocus()
            val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.showSoftInput(binding.searchInput, InputMethodManager.SHOW_IMPLICIT)
        }
    }

    private fun hideSearchBar() {
        if (binding.searchInput.text.isNotEmpty()) binding.searchInput.setText("")
        binding.searchBar.visibility = View.GONE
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
        when (hintFor(position)) {
            RouteListHint.Loading -> showListHint(R.string.loading)
            RouteListHint.Failed -> showListHint(R.string.route_load_failed, R.string.retry)
            RouteListHint.EmptyGroup -> showListHint(R.string.route_group_empty, R.string.retry)
            RouteListHint.NoMatches -> showListHint(R.string.proxy_filter_empty, R.string.proxy_clear_filter)
            RouteListHint.None -> showListHint(null)
        }
        updateUrlTestButtonStatus()
    }

    // Overlay just the message/action: the pager underneath must still accept swipes.
    private fun showListHint(message: Int?, action: Int? = null) {
        binding.filterEmptyView.visibility = if (message == null) View.GONE else View.VISIBLE
        if (message != null) binding.routeListMessage.setText(message)
        binding.filterResetButton.visibility = if (action == null) View.GONE else View.VISIBLE
        if (action != null) binding.filterResetButton.setText(action)
    }

    fun modeApplied(mode: TunnelState.Mode?) = menu.setConfirmedMode(mode)

    fun requestDirectTest() = startManualTest(Request.ManualTest.Direct(visibleGroup, null))

    private fun startManualTest(test: Request.ManualTest) {
        if (groupNames.isEmpty() || adapter.states.any { it.urlTesting }) return
        urlTesting = true
        requests.trySend(test)
        updateUrlTestButtonStatus()
    }

    fun requestLocateCurrent() {
        val position = binding.pagesView.currentItem
        if (!adapter.scrollToSelected(position)) {
            val hasFilter = searchQuery.isNotEmpty() || uiStore.proxyRegionFilter.isNotEmpty()
            val message = if (hasFilter && adapter.hasSelectionAt(position))
                R.string.route_locate_filtered else R.string.route_locate_unavailable
            Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
        }
    }

    private fun updateUrlTestButtonStatus() {
        if (verticalBottomScrolled || horizontalScrolling || urlTesting || adapter.itemCountAt(binding.pagesView.currentItem) <= 0) {
            binding.locateFloatView.hide()
        } else {
            binding.locateFloatView.show()
        }

        if (urlTesting) {
            binding.urlTestView.visibility = View.GONE
            binding.urlTestProgressView.visibility = View.VISIBLE
        } else {
            binding.urlTestView.visibility = View.VISIBLE
            binding.urlTestProgressView.visibility = View.GONE
        }
    }
}