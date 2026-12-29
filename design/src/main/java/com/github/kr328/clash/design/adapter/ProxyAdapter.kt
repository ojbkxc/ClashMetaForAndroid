package com.github.kr328.clash.design.adapter

import android.view.ViewGroup
import androidx.recyclerview.widget.DiffUtil
import androidx.recyclerview.widget.ListAdapter
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.design.component.ProxyView
import com.github.kr328.clash.design.component.ProxyViewConfig
import com.github.kr328.clash.design.component.ProxyViewState
import com.github.kr328.clash.design.model.RouteLatencyLabel
import com.github.kr328.clash.core.model.Proxy

class ProxyAdapter(
    private val config: ProxyViewConfig,
    private val clicked: (String) -> Unit,
    private val actions: (Proxy, String) -> Unit,
) : ListAdapter<ProxyViewState, ProxyAdapter.Holder>(ProxyDiffCallback()) {
    
    class Holder(val view: ProxyView) : RecyclerView.ViewHolder(view)
    
    var selectable: Boolean = false
    
    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        return Holder(ProxyView(config.context, config))
    }

    override fun onBindViewHolder(holder: Holder, position: Int) = bind(holder, position, layout = true)

    override fun onBindViewHolder(holder: Holder, position: Int, payloads: MutableList<Any>) {
        // The width-only card geometry never changes for new measurements or
        // test receipts, so updated labels do not need to remeasure the grid.
        bind(holder, position, layout = payloads.isEmpty() || payloads.any { it != ReceiptChanged })
    }

    private fun bind(holder: Holder, position: Int, layout: Boolean) {
        val current = getItem(position)

        holder.view.apply {
            state = current

            setOnClickListener {
                clicked(current.proxy.name)
            }

            val isSelector = current.selectable

            val testId = current.proxy.nodeTestId
            val canRetest = when (current.latency) {
                RouteLatencyLabel.Numeric, RouteLatencyLabel.Pending, RouteLatencyLabel.Failed -> true
                else -> false
            }
            if (current.latency != RouteLatencyLabel.Hidden) {
                setOnLongClickListener { actions(current.proxy, testId.takeIf { canRetest }.orEmpty()); true }
            } else {
                setOnLongClickListener(null)
                isLongClickable = false
            }
            isFocusable = isSelector || isLongClickable
            isClickable = isSelector

            updateState(true)
            refreshSemantics()
            if (layout) requestLayout()
            invalidate()
        }
    }

    override fun getItemId(position: Int): Long {
        return getItem(position).proxy.name.hashCode().toLong()
    }

    fun updateStates(newStates: List<ProxyViewState>, onCommitted: () -> Unit = {}) {
        submitList(newStates) { onCommitted() }
    }

    private object ReceiptChanged

    private class ProxyDiffCallback : DiffUtil.ItemCallback<ProxyViewState>() {
        override fun getChangePayload(oldItem: ProxyViewState, newItem: ProxyViewState): Any? {
            return ReceiptChanged.takeIf {
                oldItem.proxy.title == newItem.proxy.title && oldItem.proxy.subtitle == newItem.proxy.subtitle &&
                    oldItem.proxy.isGroup == newItem.proxy.isGroup && oldItem.proxy.type == newItem.proxy.type
            }
        }

        override fun areItemsTheSame(oldItem: ProxyViewState, newItem: ProxyViewState): Boolean {
            return oldItem.proxy.name == newItem.proxy.name
        }

        override fun areContentsTheSame(oldItem: ProxyViewState, newItem: ProxyViewState): Boolean {
            return oldItem.selectable == newItem.selectable &&
                   oldItem.sharesLinkState(newItem) &&
                   oldItem.proxy.type == newItem.proxy.type &&
                   oldItem.proxy.isGroup == newItem.proxy.isGroup &&
                   oldItem.displayLatency == newItem.displayLatency &&
                   oldItem.proxy.nodeDelay == newItem.proxy.nodeDelay &&
                   oldItem.proxy.nodeDelayKind == newItem.proxy.nodeDelayKind &&
                   oldItem.proxy.nodeTestState == newItem.proxy.nodeTestState &&
                   oldItem.proxy.nodeTestId == newItem.proxy.nodeTestId &&
                   oldItem.proxy.nodeShareId == newItem.proxy.nodeShareId &&
                   oldItem.proxy.name == newItem.proxy.name &&
                   oldItem.proxy.title == newItem.proxy.title &&
                   oldItem.proxy.subtitle == newItem.proxy.subtitle
        }
    }
}