package com.github.kr328.clash.design.adapter

import android.view.ViewGroup
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.design.component.ProxyPageFactory
import com.github.kr328.clash.design.component.ProxyViewConfig
import com.github.kr328.clash.design.component.ProxyViewState
import com.github.kr328.clash.design.model.ProxyPageState
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.ui.Surface
import com.github.kr328.clash.design.util.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class ProxyPageAdapter(
    private val surface: Surface,
    private val config: ProxyViewConfig,
    private val adapters: List<ProxyAdapter>,
    private val stateChanged: (Int) -> Unit,
) : RecyclerView.Adapter<ProxyPageFactory.Holder>() {
    private val factory = ProxyPageFactory(config)
    private var parent: RecyclerView? = null

    val states = List(adapters.size) { ProxyPageState() }

    suspend fun updateAdapter(
        position: Int,
        proxies: List<Proxy>,
        selectable: Boolean,
        parent: ProxyState,
        links: Map<String, ProxyState>
    ) {
        val states = withContext(Dispatchers.Default) {
            proxies.map {
                val link = if (it.isGroup) links[it.name] else null

                ProxyViewState(config, it, parent, link)
            }
        }

        withContext(Dispatchers.Main) {
            adapters[position].apply {
                this.selectable = selectable
                this.updateStates(states)
            }

            requestRedrawVisible()
        }
    }

    fun itemCountAt(position: Int): Int {
        return adapters.getOrNull(position)?.itemCount ?: 0
    }

    fun scrollToSelected(position: Int): Boolean {
        val targetIndex = adapters.getOrNull(position)
            ?.currentList
            ?.indexOfFirst { it.isSelected }
            ?: -1
        if (targetIndex < 0) return false
        val recycler = parent?.firstVisibleView?.let { factory.fromRoot(it).recyclerView }
            ?: return false
        recycler.smoothScrollToPosition(targetIndex)
        return true
    }

    fun requestRedrawVisible() {
        factory.fromRoot(parent?.firstVisibleView ?: return)
            .recyclerView.invalidateChildren()
    }

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): ProxyPageFactory.Holder {
        val holder = factory.newInstance()
        val density = config.context.resources.displayMetrics.density
        val padH = (8f * density).toInt()
        val padTop = (8f * density).toInt()
        val padBottom = (72f * density).toInt()

        holder.recyclerView.apply {
            setPaddingRelative(padH, padTop, padH, padBottom + surface.insets.bottom)
            surface.addOnPropertyChangedCallback(object : androidx.databinding.Observable.OnPropertyChangedCallback() {
                override fun onPropertyChanged(sender: androidx.databinding.Observable?, propertyId: Int) {
                    if (propertyId == com.github.kr328.clash.design.BR.insets) {
                        setPaddingRelative(padH, padTop, padH, padBottom + surface.insets.bottom)
                    }
                }
            })
            addScrolledToBottomObserver { view, bottom ->
                val position = view.position
                val state = states[position]

                if (state.bottom != bottom) {
                    state.bottom = bottom
                    stateChanged(position)
                }
            }
        }

        return holder
    }

    override fun onBindViewHolder(holder: ProxyPageFactory.Holder, position: Int) {
        val adapter = adapters[position]

        states[position].bottom = false

        holder.recyclerView.apply {
            this.position = position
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
        this.parent = null
    }

    private var RecyclerView.position: Int
        get() = tag as? Int ?: -1
        set(value) {
            tag = value
        }
}