package com.github.kr328.clash.design.adapter

import android.view.View
import android.view.ViewGroup
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.design.component.ProxyPageFactory
import com.github.kr328.clash.design.component.ProxyViewConfig
import com.github.kr328.clash.design.component.ProxyViewState
import com.github.kr328.clash.design.model.ProxyPageState
import com.github.kr328.clash.design.model.ProxyCardInteraction
import com.github.kr328.clash.design.model.RouteRegionFilter
import com.github.kr328.clash.design.model.RouteFilterViewport
import com.github.kr328.clash.design.model.RouteNodePresentation
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.model.NodeShareInteraction
import com.github.kr328.clash.design.model.RouteLatencyLabel
import com.github.kr328.clash.design.ui.Surface
import com.github.kr328.clash.design.util.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

class ProxyPageAdapter(
    private val surface: Surface,
    private val config: ProxyViewConfig,
    changeColumns: (Int) -> Unit,
    private val adapters: List<ProxyAdapter>,
) : RecyclerView.Adapter<ProxyPageFactory.Holder>() {
    private val factory = ProxyPageFactory(config, changeColumns)
    private var parent: RecyclerView? = null
    // The screen retains only its current group; other slots have no row snapshot.
    private val snapshots = arrayOfNulls<List<ProxyViewState>>(adapters.size)
    private val confirmedParents = arrayOfNulls<ProxyState>(adapters.size)
    private val generations = IntArray(adapters.size)
    private val filterVersions = IntArray(adapters.size)
    private val filterViewports = List(adapters.size) { RouteFilterViewport() }
    private val committedVersions = IntArray(adapters.size) { -1 }
    private val counts = IntArray(adapters.size) { -1 }
    private val interactions = List(adapters.size) { ProxyCardInteraction() }

    val states = List(adapters.size) { ProxyPageState() }

    suspend fun updateAdapter(
        position: Int,
        proxies: List<Proxy>,
        selectable: Boolean,
        parent: ProxyState,
        links: Map<String, ProxyState>,
        canPublish: () -> Boolean,
    ): Boolean {
        val generation = ++generations[position]
        val states = withContext(Dispatchers.Default) {
            proxies.mapIndexed { index, proxy ->
                if (index % 64 == 0) ensureActive()
                val link = if (proxy.isGroup) links[proxy.name] else null

                ProxyViewState(config, proxy, parent, link, selectable, interactions[position])
            }
        }

        if (generation != generations[position] || !canPublish()) return false
        committedVersions[position] = -1
        confirmedParents[position] = parent
        snapshots[position] = states
        adapters[position].selectable = selectable
        return true
    }

    data class FilterResult(val hintCount: Int, val collapsible: Boolean)

    suspend fun filter(position: Int, pattern: String, query: String, showHints: Boolean,
        onCommitted: () -> Unit): FilterResult? {
        val source = snapshots[position] ?: return null
        val version = ++filterVersions[position]
        val regions = RouteRegionFilter(pattern)
        val selectedName = confirmedParents[position]?.now
        val result = withContext(Dispatchers.Default) {
            val matches = if (pattern.isEmpty() && query.isEmpty()) source else source.filterIndexed { index, state ->
                if (index % 64 == 0) ensureActive()
                val proxy = state.proxy
                regions.matches(proxy.name) &&
                    (query.isEmpty() || proxy.name.contains(query, ignoreCase = true) ||
                        proxy.title.contains(query, ignoreCase = true) ||
                        proxy.subtitle.contains(query, ignoreCase = true))
            }
            RouteNodePresentation.arrange(matches, showHints, query.isNotEmpty(),
                { it.subscriptionHint },
                { it.proxy.name == selectedName })
        }
        if (version != filterVersions[position] || source !== snapshots[position] || confirmedParents[position]?.now != selectedName) return null
        counts[position] = result.visible.size
        adapters[position].updateStates(result.visible) {
            if (version == filterVersions[position] && source === snapshots[position] && confirmedParents[position]?.now == selectedName) {
                committedVersions[position] = version
                if (filterViewports[position].committed(pattern, query)) scrollToFirst(position)
                onCommitted()
            }
        }
        // A group can be linked by visible nodes on other pages. Coalesce redraws per frame.
        val pager = parent
        if (pager != null && !redrawQueued) {
            redrawQueued = true
            pager.postOnAnimation {
                redrawQueued = false
                requestRedrawVisible()
            }
        }
        return FilterResult(result.hintCount, result.collapsible)
    }

    fun invalidateGroup(position: Int) {
        ++generations[position]
        ++filterVersions[position]
        confirmedParents[position] = null
        snapshots[position] = null
        counts[position] = -1
        adapters[position].updateStates(emptyList())
    }

    fun setSelectionPending(position: Int?, name: String?) {
        for (index in interactions.indices) {
            if (interactions[index].selection(name.takeIf { index == position })) redrawPage(index)
        }
    }

    fun setSingleNodeTesting(position: Int, nodeId: String?) {
        if (interactions.getOrNull(position)?.test(nodeId) == true) redrawPage(position)
    }

    // Hint labels pass a narrow value-shaped classifier before entering a
    // read-only summary. It is deliberately not a second source of quota data.
    fun subscriptionHintsAt(position: Int): List<String> =
        snapshots.getOrNull(position).orEmpty().asSequence()
            .filter { it.subscriptionHint }.map { it.proxy.name.trim() }.distinct().toList()

    fun itemCountAt(position: Int): Int = counts.getOrNull(position) ?: 0

    fun sourceCountAt(position: Int): Int = snapshots.getOrNull(position)?.size ?: -1

    fun selectedNameAt(position: Int): String? = confirmedParents.getOrNull(position)?.now
        ?.takeIf { selected -> selected.isNotBlank() && snapshots[position]?.singleOrNull { it.proxy.name == selected } != null }

    fun canSelectAt(position: Int) = snapshots.getOrNull(position) != null && adapters.getOrNull(position)?.selectable == true

    fun canSelectMember(position: Int, name: String): Boolean =
        canSelectAt(position) && snapshots[position]?.singleOrNull { it.proxy.name == name } != null

    fun canActOnNode(target: NodeShareInteraction.Target): Boolean {
        val state = snapshots.getOrNull(target.index)?.singleOrNull { it.proxy.name == target.name } ?: return false
        return state.latency != RouteLatencyLabel.Hidden &&
            state.proxy.nodeShareId == target.shareId &&
            (target.testId.isEmpty() || target.testId == state.proxy.nodeTestId)
    }

    fun hasSubscriptionHintsAt(position: Int): Boolean =
        snapshots.getOrNull(position)?.any { it.subscriptionHint } == true

    fun hasSelectionAt(position: Int): Boolean =
        selectedNameAt(position) != null

    private fun scrollToFirst(position: Int) {
        val recycler = (parent?.findViewHolderForAdapterPosition(position) as? ProxyPageFactory.Holder)?.recyclerView
            ?: return
        if (adapters[position].currentList.isEmpty()) return
        (recycler.layoutManager as? androidx.recyclerview.widget.LinearLayoutManager)
            ?.scrollToPositionWithOffset(0, 0)
    }

    fun scrollToSelected(position: Int): Boolean {
        val name = selectedNameAt(position) ?: return false
        if (committedVersions[position] != filterVersions[position]) return false
        val target = snapshots[position]?.singleOrNull { it.proxy.name == name } ?: return false
        val targetIndex = adapters[position].currentList.indexOfFirst { it === target }
        if (targetIndex < 0) return false
        val recycler = (parent?.findViewHolderForAdapterPosition(position) as? ProxyPageFactory.Holder)?.recyclerView
            ?: return false
        recycler.smoothScrollToPosition(targetIndex)
        return true
    }

    fun refreshColumns() {
        val pager = parent ?: return
        for (i in 0 until pager.childCount) {
            val list = factory.fromRoot(pager.getChildAt(i)).recyclerView
            list.requestLayout()
            list.invalidateChildren()
        }
    }

    private var redrawQueued = false

    fun requestRedrawVisible() {
        val pager = parent ?: return
        for (i in 0 until pager.childCount) redrawList(factory.fromRoot(pager.getChildAt(i)).recyclerView)
    }

    private fun redrawPage(position: Int) {
        val holder = parent?.findViewHolderForAdapterPosition(position) as? ProxyPageFactory.Holder ?: return
        redrawList(holder.recyclerView)
    }

    private fun redrawList(list: RecyclerView) {
        for (j in 0 until list.childCount) {
            val view = list.getChildAt(j) as? com.github.kr328.clash.design.component.ProxyView ?: continue
            view.refreshSemantics()
            view.invalidate()
        }
    }

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): ProxyPageFactory.Holder {
        val holder = factory.newInstance()
        val density = config.context.resources.displayMetrics.density
        val padH = (12f * density).toInt()
        val padTop = (8f * density).toInt()
        val padBottom = (8f * density).toInt()

        holder.recyclerView.apply {
            setPaddingRelative(padH, padTop, padH, padBottom + surface.insets.bottom)
            val callback = object : androidx.databinding.Observable.OnPropertyChangedCallback() {
                override fun onPropertyChanged(sender: androidx.databinding.Observable?, propertyId: Int) {
                    if (propertyId == com.github.kr328.clash.design.BR.insets) {
                        setPaddingRelative(padH, padTop, padH, padBottom + surface.insets.bottom)
                    }
                }
            }
            // A Surface lives for the activity; don't retain detached/recycled page holders.
            addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(v: View) {
                    setPaddingRelative(padH, padTop, padH, padBottom + surface.insets.bottom)
                    surface.addOnPropertyChangedCallback(callback)
                }

                override fun onViewDetachedFromWindow(v: View) {
                    surface.removeOnPropertyChangedCallback(callback)
                }
            })
        }

        return holder
    }

    override fun onBindViewHolder(holder: ProxyPageFactory.Holder, position: Int) {
        val adapter = adapters[position]

        holder.recyclerView.apply {
            this.swapAdapter(adapter, false)
        }
    }

    override fun getItemCount(): Int {
        return adapters.size
    }

    override fun onAttachedToRecyclerView(recyclerView: RecyclerView) {
        this.parent = recyclerView
        recyclerView.isFocusable = false
    }

    override fun onDetachedFromRecyclerView(recyclerView: RecyclerView) {
        redrawQueued = false
        this.parent = null
    }
}
