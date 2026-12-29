package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import android.widget.LinearLayout
import androidx.appcompat.widget.AppCompatButton
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import androidx.recyclerview.widget.ConcatAdapter
import androidx.recyclerview.widget.RecyclerView
import androidx.core.widget.addTextChangedListener
import com.github.kr328.clash.design.adapter.AppAdapter
import com.github.kr328.clash.design.component.AccessControlMenu
import com.github.kr328.clash.design.databinding.DesignAccessControlBinding
import com.github.kr328.clash.design.databinding.DialogSearchBinding
import com.github.kr328.clash.design.dialog.FullScreenDialog
import com.github.kr328.clash.design.model.AppInfo
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.*
import com.github.kr328.clash.service.model.AccessControlMode
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel

class AccessControlDesign(
    context: Context,
    uiStore: UiStore,
    private val selected: MutableSet<String>,
    mode: AccessControlMode,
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

    var mode: AccessControlMode = mode
        private set
    private val modes = arrayOf(R.string.allow_all_apps, R.string.allow_selected_apps, R.string.deny_selected_apps)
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

        fun modeHint() = when (this@AccessControlDesign.mode) {
            AccessControlMode.AcceptAll -> R.string.nested_apps_all
            AccessControlMode.AcceptSelected -> R.string.nested_apps_include
            AccessControlMode.DenySelected -> R.string.nested_apps_exclude
        }
        val header = object : RecyclerView.Adapter<RecyclerView.ViewHolder>() {
            override fun getItemCount() = 1
            override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): RecyclerView.ViewHolder {
                val content = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
                val help = context.layoutInflater.inflate(R.layout.component_nested_settings_intro, content, false) as TextView
                help.setText(R.string.app_vpn_scope_help)
                content.addView(help)
                val choice = AppCompatButton(context).apply {
                    isAllCaps = false
                    minHeight = (48 * resources.displayMetrics.density).toInt()
                    setText(modes[this@AccessControlDesign.mode.ordinal])
                    setOnClickListener {
                        MaterialAlertDialogBuilder(context)
                            .setTitle(R.string.access_control_mode)
                            .setSingleChoiceItems(modes.map(context::getText).toTypedArray(), this@AccessControlDesign.mode.ordinal) { dialog, which ->
                                this@AccessControlDesign.mode = AccessControlMode.values()[which]
                                dialog.dismiss()
                                notifyItemChanged(0)
                            }
                            .setNegativeButton(android.R.string.cancel, null)
                            .show()
                    }
                }
                content.addView(choice)
                val hint = context.layoutInflater.inflate(R.layout.component_nested_settings_intro, content, false) as TextView
                content.addView(hint)
                val save = AppCompatButton(context).apply {
                    isAllCaps = false
                    minHeight = (48 * resources.displayMetrics.density).toInt()
                    setText(R.string.app_vpn_scope_apply)
                    setOnClickListener { requests.trySend(Request.Apply) }
                }
                content.addView(save)
                return object : RecyclerView.ViewHolder(content) {}
            }

            override fun onBindViewHolder(holder: RecyclerView.ViewHolder, position: Int) {
                (holder.itemView as LinearLayout).let {
                    (it.getChildAt(1) as TextView).setText(modes[this@AccessControlDesign.mode.ordinal])
                    (it.getChildAt(2) as TextView).setText(modeHint())
                }
            }
        }
        binding.mainList.recyclerList.also {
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