package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.widget.addTextChangedListener
import androidx.recyclerview.widget.ConcatAdapter
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.design.adapter.AppAdapter
import com.github.kr328.clash.design.component.AccessControlMenu
import com.github.kr328.clash.design.databinding.DesignAccessControlBinding
import com.github.kr328.clash.design.databinding.DialogSearchBinding
import com.github.kr328.clash.design.databinding.PreferenceClickableBinding
import com.github.kr328.clash.design.dialog.FullScreenDialog
import com.github.kr328.clash.design.model.AppInfo
import com.github.kr328.clash.design.model.AppScopeLabels
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.*
import com.github.kr328.clash.service.model.AccessControlMode
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel

class AccessControlDesign(
    context: Context,
    uiStore: UiStore,
    private val selected: MutableSet<String>,
    initialMode: AccessControlMode,
) : Design<AccessControlDesign.Request>(context) {
    enum class Request {
        ReloadApps,
        SelectAll,
        SelectNone,
        SelectInvert,
        Import,
        Export,
        Apply,
    }

    private val binding = DesignAccessControlBinding
        .inflate(context.layoutInflater, context.root, false)

    var mode: AccessControlMode = initialMode
        private set

    private class ScopeHeader(content: LinearLayout, val choice: PreferenceClickableBinding) :
        RecyclerView.ViewHolder(content)

    private val adapter = AppAdapter(context, selected)

    private val menu: AccessControlMenu by lazy {
        AccessControlMenu(context, binding.menuView, uiStore, requests)
    }

    val apps: List<AppInfo>
        get() = adapter.apps

    override val root: View
        get() = binding.root

    suspend fun patchApps(apps: List<AppInfo>) {
        adapter.swapDataSet(adapter::apps, apps, false)
    }

    suspend fun rebindAll() {
        withContext(Dispatchers.Main) {
            adapter.rebindAll()
        }
    }

    init {
        binding.self = this

        binding.activityBarLayout.applyFrom(context)

        binding.accessBody.limitReadableWidth()
        val header = object : RecyclerView.Adapter<ScopeHeader>() {
            override fun getItemCount() = 1

            override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): ScopeHeader {
                val content = LinearLayout(context).apply {
                    orientation = LinearLayout.VERTICAL
                    layoutParams = RecyclerView.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                    )
                }
                val choice = PreferenceClickableBinding.inflate(context.layoutInflater, content, false)
                content.addView(choice.root)
                choice.summaryView.visibility = View.VISIBLE
                choice.root.setOnClickListener {
                    val modes = AccessControlMode.values()
                    val labels = modes.map { context.getText(AppScopeLabels.title(it)) }.toTypedArray()
                    MaterialAlertDialogBuilder(context)
                        .setTitle(R.string.access_control_mode)
                        .setSingleChoiceItems(labels, mode.ordinal) { dialog, which ->
                            mode = modes[which]
                            dialog.dismiss()
                            notifyItemChanged(0)
                        }
                        .setNegativeButton(android.R.string.cancel, null)
                        .show()
                }
                val help = context.layoutInflater.inflate(R.layout.component_nested_settings_intro, content, false) as TextView
                help.setText(R.string.app_vpn_scope_help)
                content.addView(help)
                return ScopeHeader(content, choice)
            }

            override fun onBindViewHolder(holder: ScopeHeader, position: Int) {
                holder.choice.titleView.setText(AppScopeLabels.title(mode))
                holder.choice.summaryView.setText(AppScopeLabels.hint(mode))
            }
        }
        binding.recyclerList.also {
            it.bindAppBarElevation(binding.activityBarLayout)
            it.applyLinearAdapter(context, ConcatAdapter(header, adapter))
        }

        binding.applyView.setOnClickListener { requests.trySend(Request.Apply) }
        binding.menuView.setOnClickListener {
            menu.show()
        }

        binding.searchView.setOnClickListener {
            launch {
                try {
                    requestSearch()
                } finally {
                    withContext(NonCancellable) {
                        rebindAll()
                    }
                }
            }
        }
    }

    private suspend fun requestSearch() {
        coroutineScope {
            val binding = DialogSearchBinding
                .inflate(context.layoutInflater, context.root, false)
            val adapter = AppAdapter(context, selected)
            val dialog = FullScreenDialog(context)
            val filter = Channel<Unit>(Channel.CONFLATED)

            dialog.setContentView(binding.root)

            binding.surface = dialog.surface
            binding.searchHeader.limitReadableWidth()
            binding.mainList.limitReadableWidth()
            binding.emptyMessage.limitReadableWidth()
            binding.mainList.applyLinearAdapter(context, adapter)
            binding.keywordView.addTextChangedListener {
                filter.trySend(Unit)
            }
            binding.closeView.setOnClickListener {
                dialog.dismiss()
            }

            dialog.setOnDismissListener {
                cancel()
            }

            dialog.setOnShowListener {
                binding.keywordView.requestTextInput()
            }

            dialog.show()

            while (isActive) {
                filter.receive()

                val keyword = binding.keywordView.text?.toString()?.trim().orEmpty()

                val apps: List<AppInfo> = if (keyword.isEmpty()) {
                    emptyList()
                } else {
                    withContext(Dispatchers.Default) {
                        apps.filter {
                            it.label.contains(keyword, ignoreCase = true) ||
                                    it.packageName.contains(keyword, ignoreCase = true)
                        }
                    }
                }

                // A slow filter result must not overwrite a newer query.
                if (binding.keywordView.text?.toString()?.trim().orEmpty() != keyword) continue
                adapter.patchDataSet(adapter::apps, apps, false, AppInfo::packageName)
                binding.emptyMessage.setText(if (keyword.isEmpty()) R.string.ui_app_search_hint
                    else R.string.ui_app_search_no_match)
                binding.emptyMessage.visibility = if (apps.isEmpty()) View.VISIBLE else View.GONE

                delay(120)
            }
        }
    }
}