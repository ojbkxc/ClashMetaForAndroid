package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.widget.addTextChangedListener
import androidx.recyclerview.widget.LinearLayoutManager
import androidx.recyclerview.widget.RecyclerView
import androidx.recyclerview.widget.DiffUtil
import androidx.recyclerview.widget.ListAdapter
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LocalAppItem
import com.github.kr328.clash.design.model.LocalAppRoute
import com.github.kr328.clash.design.model.LocalAppRoutes
import com.github.kr328.clash.design.model.RouteSubscriptionHint
import com.github.kr328.clash.design.util.resolveThemedColor
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/** Applied app rules are server receipts; this view never modifies app eligibility or the VPN inclusion list. */
internal class LocalAppRoutePanel(
    context: Context,
    private val scope: CoroutineScope,
    private val save: (LocalAppRoutes, String, String, Boolean) -> Unit,
) : LinearLayout(context) {
    private val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private var receipt: LocalAppRoutes? = null
    private var catalog: List<LocalAppItem> = emptyList()
    private var catalogReady = false
    private var busy = false
    private var readFailed = false
    private var onlySaved = false
    private var epoch = 0L
    private var highlightPending: String? = null
    private val selectedBg = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val selectedFg = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val idleBg = context.resolveThemedColor(R.attr.colorSubtlePill)
    private var editor: androidx.appcompat.app.AppCompatDialog? = null
    private val hint = text(12f, secondary)
    private val search = EditText(context)
    private val saved = text(14f, primary)
    private val all = text(14f, primary)
    private val list = RecyclerView(context)
    private val adapter = Rows()
    val canReset: Boolean get() = !busy && !readFailed && receipt?.let { it.canRestore && it.routes.isNotEmpty() } == true
    val saving: Boolean get() = busy

    init {
        orientation = VERTICAL
        setPadding(dp(16),dp(6),dp(16),0)
        addView(text(12f, secondary).apply { setText(R.string.local_app_policy_help) })
        addView(hint, LayoutParams(-1,-2).apply { topMargin = dp(6) })
        search.apply {
            setSingleLine(true)
            setHint(R.string.local_app_search)
            minHeight = dp(48)
            setPadding(dp(12),dp(6),dp(12),dp(6))
            setTextSize(14f)
            setBackgroundResource(R.drawable.bg_settings_disclosure_surface)
            addTextChangedListener { render() }
        }
        addView(search,LayoutParams(-1,-2))
        val filters = LinearLayout(context).apply { orientation = HORIZONTAL }
        for ((item,label) in listOf(saved to R.string.local_app_saved, all to R.string.local_app_all)) {
            item.setText(label)
            item.gravity = Gravity.CENTER
            item.minHeight = dp(48)
            item.isClickable = true
            item.isFocusable = true
            item.setBackgroundResource(R.drawable.bg_home_card_press)
            item.setOnClickListener {
                onlySaved = item === saved
                render()
            }
            filters.addView(item,LayoutParams(0,-2,1f).apply {
                if(item === all) marginStart=dp(6)
            })
        }
        addView(filters)
        list.layoutManager = LinearLayoutManager(context)
        list.adapter = adapter
        addView(list,LayoutParams(-1,0,1f))
        render()
    }

    fun update(snapshot: LocalAppRoutes?, apps: List<LocalAppItem>? = null, failed: Boolean = false,
               highlight: String? = null) {
        if (receipt != snapshot) { epoch++; editor?.dismiss() }
        receipt = snapshot
        readFailed = failed
        busy = false
        if (apps != null) { catalog = apps; catalogReady = true }
        if (highlight != null) {
            onlySaved = true
            highlightPending = highlight
            search.text.clear()
        }
        render()
    }

    fun invalidatePolicy() {
        epoch++
        editor?.dismiss()
        receipt = null
        busy = false
        render()
    }

    private fun render() {
        val snapshot = receipt
        val savedMap = snapshot?.routes?.associateBy { it.packageName }.orEmpty()
        val installed = catalog.associateBy { it.packageName }
        val items = catalog + savedMap.keys.filterNot(installed::containsKey).map { LocalAppItem(it,it,false,false) }
        val needle = search.text?.toString()?.trim().orEmpty()
        val filtered = items.filter {
            (!onlySaved || it.packageName in savedMap) &&
                (it.label.contains(needle,true) || it.packageName.contains(needle,true) ||
                    savedMap[it.packageName]?.group?.contains(needle,true) == true)
        }.sortedWith(compareByDescending<LocalAppItem> { it.packageName in savedMap }.thenBy { it.label.lowercase() })
        val notice = when {
            busy -> R.string.local_app_saving
            readFailed -> R.string.local_app_read_failed
            snapshot?.status == "unsupported" -> R.string.local_app_unsupported
            snapshot?.status == "inactive" -> R.string.local_app_inactive
            snapshot?.status == "pending" -> R.string.local_app_pending
            snapshot?.status == "invalid" -> R.string.local_app_reselect
            snapshot?.status == "failed" -> R.string.local_app_read_failed
            snapshot == null || !catalogReady -> R.string.local_app_loading
            filtered.isEmpty() -> R.string.local_app_empty
            else -> null
        }
        hint.visibility = if (notice == null) GONE else VISIBLE
        notice?.let(hint::setText)
        for ((tab, selected) in listOf(saved to onlySaved, all to !onlySaved)) {
            tab.isSelected = selected
            tab.setTextColor(if (selected) selectedFg else primary)
            tab.setTypeface(null, if (selected) Typeface.BOLD else Typeface.NORMAL)
            tab.background = GradientDrawable().apply { cornerRadius=dp(20).toFloat();setColor(if(selected) selectedBg else idleBg) }
        }
        val enabled = !busy && !readFailed
        val rows = filtered.map { item ->
            val route = savedMap[item.packageName]
            AppRow(item, route, enabled && (snapshot?.canEdit == true && item.installed && item.eligible ||
                snapshot?.canRestore == true && route != null))
        }
        adapter.submitList(rows) {
            val highlight = highlightPending ?: return@submitList
            adapter.currentList.indexOfFirst { it.item.packageName == highlight }
                .takeIf { it >= 0 }?.let(list::scrollToPosition)
            highlightPending = null
        }
    }

    private fun choose(item: LocalAppItem) {
        val snapshot = receipt ?: return
        if (busy || readFailed) return
        val current = snapshot.group(item.packageName)
        val targets = if (snapshot.canEdit && item.eligible && item.installed)
            snapshot.selectableGroups.filter { it.isNotBlank() && !RouteSubscriptionHint.matches(it) } else emptyList()
        val choices = listOf("") + targets
        val candidates = if (current.isNotEmpty() && current !in choices) choices + current else choices
        val disabled = candidates.indices.filter { index ->
            val chosen = candidates[index]
            if (chosen.isEmpty()) !snapshot.canRestore || current.isEmpty()
            else chosen !in targets
        }.toSet()
        if (disabled.size == candidates.size) return
        val version = epoch
        fun confirm(group: String) {
            if (epoch != version || receipt?.sameVersion(snapshot) != true || busy) return
            editor = MaterialAlertDialogBuilder(context)
                .setTitle(R.string.local_app_confirm_title)
                .setMessage(context.getString(R.string.local_app_confirm, item.label,
                    group.ifEmpty { context.getString(R.string.local_app_follow) }))
                .setNegativeButton(android.R.string.cancel,null)
                .setPositiveButton(R.string.local_purpose_save_apply) { _,_ ->
                    if (epoch == version && receipt?.sameVersion(snapshot) == true && !busy) {
                        busy = true
                        render()
                        save(snapshot,item.packageName,group,false)
                    }
                }.show()
        }
        editor = showProxyChoiceSheet(context,item.label,
            candidates.map { it.ifEmpty { context.getString(R.string.local_app_follow) } },
            candidates.indexOf(current),ProxyChoiceSheetOptions(
                explanation=context.getString(R.string.local_app_policy_help),
                searchHint=R.string.local_purpose_target_search,
                disabled=disabled,
            )) { index ->
            if (index !in disabled && index in candidates.indices) confirm(candidates[index])
        }
    }

    fun reset() {
        val snapshot = receipt ?: return
        if (!canReset) return
        val version = epoch
        editor = MaterialAlertDialogBuilder(context).setTitle(R.string.local_app_reset)
            .setMessage(R.string.local_app_reset_confirm)
            .setNegativeButton(android.R.string.cancel,null)
            .setPositiveButton(R.string.local_purpose_save_apply) { _,_ ->
                if (epoch == version && receipt?.sameVersion(snapshot) == true && canReset) {
                    busy = true
                    render()
                    save(snapshot,"","",true)
                }
            }.show()
    }

    private data class AppRow(val item: LocalAppItem, val route: LocalAppRoute?, val enabled: Boolean)
    private inner class Rows : ListAdapter<AppRow, Holder>(object : DiffUtil.ItemCallback<AppRow>() {
        override fun areItemsTheSame(old: AppRow, new: AppRow) = old.item.packageName == new.item.packageName
        override fun areContentsTheSame(old: AppRow, new: AppRow) = old == new
    }) {
        override fun onCreateViewHolder(parent: ViewGroup, type:Int) = Holder()
        override fun onBindViewHolder(holder: Holder, position:Int) {
            val row = getItem(position)
            val item = row.item
            val route = row.route
            holder.name.text = item.label
            holder.detail.text = item.packageName
            val state = when {
                !item.installed -> R.string.local_app_uninstalled
                !item.eligible -> R.string.local_app_unverified
                route?.status == "applied" -> R.string.local_app_applied
                route?.status == "pending" -> R.string.local_app_pending
                route?.status == "invalid" -> R.string.local_app_reselect
                route?.status == "inactive" -> R.string.local_app_inactive
                else -> R.string.local_app_follow
            }
            holder.line.text = listOfNotNull(route?.group, context.getString(state)).joinToString(" · ")
            holder.bindIcon(item)
            holder.root.isEnabled = row.enabled
            holder.root.alpha = if (row.enabled) 1f else .7f
            holder.arrow.visibility = if (row.enabled) View.VISIBLE else View.INVISIBLE
            holder.root.setOnClickListener { if (row.enabled) choose(item) }
        }
    }

    private val iconCache = android.util.LruCache<String, Drawable.ConstantState>(32)
    private inner class Holder : RecyclerView.ViewHolder(LinearLayout(context)) {
        val root = itemView as LinearLayout
        val icon = ImageView(context)
        val name = text(15f,primary)
        val detail = text(12f,secondary)
        val line = text(12f,secondary)
        val arrow = ImageView(context).apply {
            setImageResource(R.drawable.ic_home_chevron)
            imageTintList=android.content.res.ColorStateList.valueOf(secondary)
            importantForAccessibility=IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        private var key: String? = null
        private var iconJob: kotlinx.coroutines.Job? = null
        init {
            root.orientation = HORIZONTAL
            root.gravity = Gravity.CENTER_VERTICAL
            root.minimumHeight = dp(64)
            root.setPadding(0,dp(6),0,dp(6))
            root.setBackgroundResource(R.drawable.bg_home_card_press)
            icon.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            root.addView(icon,LayoutParams(dp(36),dp(36)).apply { marginEnd=dp(10) })
            val words=LinearLayout(context).apply { orientation=VERTICAL;addView(name);addView(detail);addView(line) }
            root.addView(words,LayoutParams(0,-2,1f))
            root.addView(arrow,LayoutParams(dp(18),dp(18)).apply { marginStart=dp(4) })
        }
        fun bindIcon(item:LocalAppItem) {
            iconJob?.cancel()
            key=item.packageName
            icon.setImageDrawable(iconCache.get(item.packageName)?.newDrawable(resources))
            if(!item.installed || icon.drawable != null) return
            iconJob=scope.launch(Dispatchers.Main) {
                val drawable=withContext(Dispatchers.IO) { runCatching { context.packageManager.getApplicationIcon(item.packageName) }.getOrNull() }
                if(key==item.packageName) {
                    drawable?.constantState?.let { iconCache.put(item.packageName,it) }
                    icon.setImageDrawable(drawable)
                }
            }
        }
    }
    private fun text(size:Float,color:Int)=TextView(context).apply {textSize=size;setTextColor(color)}
    private fun dp(n:Int)=(n*resources.displayMetrics.density).roundToInt()
}
