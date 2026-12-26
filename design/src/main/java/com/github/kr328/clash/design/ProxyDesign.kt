package com.github.kr328.clash.design

import android.content.Context
import android.content.res.ColorStateList
import android.text.Editable
import android.text.TextWatcher
import android.util.TypedValue
import android.view.View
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
        object Filter : Request()
        object ReLaunch : Request()

        data class PatchMode(val mode: TunnelState.Mode?) : Request()
        data class Reload(val index: Int) : Request()
        data class Select(val index: Int, val name: String) : Request()
        data class UrlTest(val index: Int) : Request()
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
            menuView = binding.menuView,
            mode = overrideMode,
            uiStore = uiStore,
            requests = requests,
            updateConfig = {
                config.proxyLine = uiStore.proxyLine
                if (groupNames.isNotEmpty()) adapter.refreshColumns()
            },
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
        adapter.updateAdapter(position, proxies, selectable, parent, links)
        filterGroup(position)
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
        val count = adapter.filter(position, pattern, query) ?: return
        if (position == binding.pagesView.currentItem) updateFilterEmptyState(count)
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

        binding.filterResetButton.setOnClickListener {
            binding.searchInput.removeCallbacks(refreshSearch)
            searchQuery = ""
            binding.searchInput.setText("")
            hideSearchBar()
            uiStore.proxyRegionFilter = ""
            updateRegionChipStyles()
            requests.trySend(Request.Filter)
        }

        buildRegionChips()

        if (groupNames.isEmpty()) {
            binding.emptyView.visibility = View.VISIBLE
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
                        ProxyAdapter(config) { name ->
                            requests.trySend(Request.Select(index, name))
                        }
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
                        updateUrlTestButtonStatus()
                        updateFilterEmptyState(this@ProxyDesign.adapter.itemCountAt(position))
                    }
                })
            }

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

    private fun updateFilterEmptyState(visibleCount: Int) {
        val hasFilter = uiStore.proxyRegionFilter.isNotEmpty() || searchQuery.isNotBlank()
        val showFilterEmpty = groupNames.isNotEmpty() && visibleCount == 0 && hasFilter
        binding.filterEmptyView.visibility = if (showFilterEmpty) View.VISIBLE else View.GONE
        binding.pagesView.visibility = if (showFilterEmpty) View.INVISIBLE else View.VISIBLE
    }

    fun requestUrlTesting() {
        if (groupNames.isEmpty() || urlTesting) return
        urlTesting = true
        requests.trySend(Request.UrlTest(binding.pagesView.currentItem))
        updateUrlTestButtonStatus()
    }

    fun requestLocateCurrent() {
        adapter.scrollToSelected(binding.pagesView.currentItem)
    }

    private fun updateUrlTestButtonStatus() {
        if (verticalBottomScrolled || horizontalScrolling || urlTesting) {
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