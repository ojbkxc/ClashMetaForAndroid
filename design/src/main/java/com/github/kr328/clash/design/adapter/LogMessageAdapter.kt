package com.github.kr328.clash.design.adapter

import android.content.Context
import android.view.ViewGroup
import androidx.recyclerview.widget.RecyclerView
import androidx.recyclerview.widget.ListAdapter
import androidx.recyclerview.widget.DiffUtil
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.databinding.AdapterLogMessageBinding
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.resolveThemedColor

class LogMessageAdapter(
    private val context: Context,
    private val copy: (LogMessage) -> Unit,
) :
    ListAdapter<LogMessage, LogMessageAdapter.Holder>(object : DiffUtil.ItemCallback<LogMessage>() {
        // Logs have no unique record ID. Exact, identical records are interchangeable for display;
        // never use timestamp alone (multiple independent messages can share it).
        override fun areItemsTheSame(oldItem: LogMessage, newItem: LogMessage) = oldItem == newItem
        override fun areContentsTheSame(oldItem: LogMessage, newItem: LogMessage) = oldItem == newItem
    }) {
    class Holder(val binding: AdapterLogMessageBinding) : RecyclerView.ViewHolder(binding.root)

    val messages: List<LogMessage> get() = currentList

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        return Holder(
            AdapterLogMessageBinding
                .inflate(context.layoutInflater, parent, false)
        )
    }

    override fun onBindViewHolder(holder: Holder, position: Int) {
        val current = getItem(position)

        holder.binding.message = current
        // Localize the visible severity label without changing raw/exported messages.
        holder.binding.logLevelLabel.apply {
            text = when (current.level) {
                LogMessage.Level.Debug -> context.getString(R.string.debug)
                LogMessage.Level.Info -> context.getString(R.string.info)
                LogMessage.Level.Warning -> context.getString(R.string.warning)
                LogMessage.Level.Error -> context.getString(R.string.error)
                LogMessage.Level.Silent -> context.getString(R.string.silent)
                LogMessage.Level.Unknown -> current.level.name
            }
            setTextColor(context.resolveThemedColor(when (current.level) {
                LogMessage.Level.Warning -> R.attr.colorStatusWarning
                LogMessage.Level.Error -> R.attr.colorStatusError
                else -> R.attr.colorTextSecondary
            }))
        }
        holder.binding.root.setOnLongClickListener {
            copy(current)

            true
        }
    }

}