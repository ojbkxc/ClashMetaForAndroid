package com.github.kr328.clash.design.adapter

import android.view.ViewGroup
import androidx.recyclerview.widget.DiffUtil
import androidx.recyclerview.widget.ListAdapter
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.component.ProxyView
import com.github.kr328.clash.design.component.ProxyViewConfig
import com.github.kr328.clash.design.component.ProxyViewState

class ProxyAdapter(
    private val config: ProxyViewConfig,
    private val clicked: (String) -> Unit,
    private val retest: (String) -> Unit,
) : ListAdapter<ProxyViewState, ProxyAdapter.Holder>(ProxyDiffCallback()) {
    
    class Holder(val view: ProxyView) : RecyclerView.ViewHolder(view)
    
    var selectable: Boolean = false
    
    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        return Holder(ProxyView(config.context, config))
    }

    override fun onBindViewHolder(holder: Holder, position: Int) {
        val current = getItem(position)

        holder.view.apply {
            state = current

            setOnClickListener {
                clicked(current.proxy.name)
            }

            val isSelector = current.selectable

            val testId = current.proxy.nodeTestId
            if (!current.proxy.isGroup && testId.isNotEmpty()) {
                setOnLongClickListener { retest(testId); true }
            } else {
                setOnLongClickListener(null)
                isLongClickable = false
            }
            isFocusable = isSelector || isLongClickable
            isClickable = isSelector

            updateState(true)
            val directLatency = when {
                current.proxy.isGroup -> ""
                current.proxy.nodeDelay in 1 until 0xffff && current.proxy.nodeDelayKind == "tcp" ->
                    context.getString(R.string.node_tcp_latency_ms, current.proxy.nodeDelay)
                current.proxy.nodeDelay in 1 until 0xffff && current.proxy.nodeDelayKind == "quic" ->
                    context.getString(R.string.node_quic_latency_ms, current.proxy.nodeDelay)
                current.proxy.nodeTestState == "failed" -> context.getString(R.string.route_rtt_failed)
                current.proxy.nodeTestState == "pending" -> context.getString(R.string.route_rtt_pending)
                current.proxy.nodeTestState == "unsupported" -> context.getString(R.string.route_rtt_unsupported)
                else -> context.getString(R.string.node_latency_unknown)
            }
            contentDescription = listOf(current.title, current.subtitle, directLatency)
                .filter { it.isNotBlank() }.joinToString(", ")
            isSelected = current.isSelected
            requestLayout()
            invalidate()
        }
    }

    override fun getItemId(position: Int): Long {
        return getItem(position).proxy.name.hashCode().toLong()
    }

    fun updateStates(newStates: List<ProxyViewState>) {
        submitList(newStates)
    }

    private class ProxyDiffCallback : DiffUtil.ItemCallback<ProxyViewState>() {
        override fun areItemsTheSame(oldItem: ProxyViewState, newItem: ProxyViewState): Boolean {
            return oldItem.proxy.name == newItem.proxy.name
        }

        override fun areContentsTheSame(oldItem: ProxyViewState, newItem: ProxyViewState): Boolean {
            return oldItem.selectable == newItem.selectable &&
                   oldItem.proxy.type == newItem.proxy.type &&
                   oldItem.proxy.isGroup == newItem.proxy.isGroup &&
                   oldItem.proxy.delay == newItem.proxy.delay &&
                   oldItem.proxy.nodeDelay == newItem.proxy.nodeDelay &&
                   oldItem.proxy.nodeDelayKind == newItem.proxy.nodeDelayKind &&
                   oldItem.proxy.nodeTestState == newItem.proxy.nodeTestState &&
                   oldItem.proxy.nodeTestId == newItem.proxy.nodeTestId &&
                   oldItem.proxy.name == newItem.proxy.name &&
                   oldItem.proxy.title == newItem.proxy.title &&
                   oldItem.proxy.subtitle == newItem.proxy.subtitle
        }
    }
}