package com.github.kr328.clash.design.component

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.text.InputType
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.content.res.AppCompatResources
import androidx.core.view.ViewCompat
import androidx.core.widget.TextViewCompat
import androidx.core.widget.addTextChangedListener
import androidx.recyclerview.widget.DiffUtil
import androidx.recyclerview.widget.LinearLayoutManager
import androidx.recyclerview.widget.ListAdapter
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LocalAppItem
import com.github.kr328.clash.design.model.LocalAppRoute
import com.github.kr328.clash.design.model.LocalAppRoutes
import com.github.kr328.clash.design.model.RouteSubscriptionHint
import com.github.kr328.clash.design.util.limitReadableWidth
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
    private val onBusyChanged: (Boolean) -> Unit = {},
    private val onSwitchCategory: () -> Unit,
) : LinearLayout(context) {
    private val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val successColor = context.resolveThemedColor(R.attr.colorStatusSuccess)
    private val warningColor = context.resolveThemedColor(R.attr.colorStatusWarning)
    private val errorColor = context.resolveThemedColor(R.attr.colorStatusError)
    private val selectedBg = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val selectedFg = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val idleBg = context.resolveThemedColor(R.attr.colorSubtlePill)
    private var receipt: LocalAppRoutes? = null
    private var lastConfirmedProfile: String? = null
    private var catalog: List<LocalAppItem> = emptyList()
    private var catalogReady = false
    private var baseSavedMap: Map<String, LocalAppRoute> = emptyMap()
    private var sortedItems: List<LocalAppItem> = emptyList()
    private var duplicatedLabels = emptySet<String>()
    private var busy = false
    private var readFailed = false
    private var onlySaved = false
    private var renderedOnlySaved: Boolean? = null
    private var suppressSearchUpdate = false
    private var epoch = 0L
    private var highlightPending: String? = null
    private var editor: androidx.appcompat.app.AppCompatDialog? = null
    private val hint = text(13f, secondary).apply {
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val search = EditText(context)
    private val clearSearchButton = ImageButton(context).apply {
        setImageResource(R.drawable.ic_baseline_close)
        imageTintList = ColorStateList.valueOf(secondary)
        contentDescription = context.getString(R.string.clear)
        minimumHeight = dp(48)
        minimumWidth = dp(48)
        setPadding(dp(12), dp(12), dp(12), dp(12))
        scaleType = ImageView.ScaleType.CENTER_INSIDE
        val ripple = TypedValue()
        if (context.theme.resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, ripple, true))
            setBackgroundResource(ripple.resourceId)
        setOnClickListener { search.setText("") }
        visibility = View.GONE
    }
    private val saved = text(14f, primary)
    private val switchCategory = text(13f, primary)
    private val all = text(14f, primary)
    private val list = RecyclerView(context)
    private val adapter = Rows()
    val canReset: Boolean get() = !busy && !readFailed && receipt?.let { it.canRestore && it.routes.isNotEmpty() } == true
    val saving: Boolean get() = busy

    init {
        orientation = VERTICAL
        val inset = resources.getDimensionPixelSize(R.dimen.ui_page_inset)
        val relatedGap = resources.getDimensionPixelSize(R.dimen.ui_space_related)
        setPaddingRelative(inset, dp(4), inset, 0)
        limitReadableWidth()

        search.apply {
            setSingleLine(true)
            setHint(R.string.local_app_search)
            setTextColor(primary)
            setHintTextColor(secondary)
            textSize = 14f
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            if (Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            isSaveEnabled = false
            setFreezesText(false)
            background = null
            minimumHeight = dp(48)
            setPaddingRelative(dp(14), dp(8), 0, dp(8))
            val searchIcon = AppCompatResources.getDrawable(context, R.drawable.ic_ui_search_outline)
            searchIcon?.setBounds(0, 0, dp(20), dp(20))
            setCompoundDrawablesRelative(searchIcon, null, null, null)
            compoundDrawablePadding = dp(8)
            TextViewCompat.setCompoundDrawableTintList(this, ColorStateList.valueOf(secondary))
            setOnEditorActionListener { view, action, _ ->
                if (action != EditorInfo.IME_ACTION_SEARCH) false else {
                    val keyboard = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
                    keyboard?.hideSoftInputFromWindow(view.windowToken, 0)
                    true
                }
            }
            addTextChangedListener { editable ->
                clearSearchButton.visibility = if (editable.isNullOrEmpty()) View.GONE else View.VISIBLE
                if (!suppressSearchUpdate) render()
            }
        }
        val searchField = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundResource(R.drawable.bg_proxy_soft_row)
            addView(search, LayoutParams(0, -2, 1f))
            addView(clearSearchButton, LayoutParams(dp(48), dp(48)))
        }
        addView(searchField, LayoutParams(-1, -2))

        val filters = LinearLayout(context).apply { orientation = HORIZONTAL }
        for ((item, label) in listOf(saved to R.string.local_app_saved,
            switchCategory to R.string.local_purpose_switch_apps, all to R.string.local_app_all)) {
            item.setText(label)
            item.gravity = Gravity.CENTER
            item.minHeight = dp(48)
            item.setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
            item.isClickable = true
            item.isFocusable = true
            if (item === switchCategory) {
                item.contentDescription = context.getString(R.string.local_purpose_switch_to_websites)
                item.background = tabBackground(false)
                item.typeface = Typeface.DEFAULT_BOLD
                item.setOnClickListener { if (!busy) onSwitchCategory() }
            } else item.setOnClickListener {
                if (onlySaved != (item === saved)) {
                    onlySaved = item === saved
                    render()
                }
            }
            filters.addView(item, LayoutParams(0, -2, 1f).apply {
                if (item !== saved) marginStart = dp(4)
            })
        }
        addView(filters, LayoutParams(-1, -2).apply { topMargin = relatedGap; bottomMargin = dp(4) })
        addView(hint, LayoutParams(-1, -2).apply { topMargin = dp(4) })

        list.layoutManager = LinearLayoutManager(context)
        list.adapter = adapter
        list.clipToPadding = false
        list.setPaddingRelative(0, dp(4), 0, inset)
        addView(list, LayoutParams(-1, 0, 1f))
        render()
    }

    private fun rebuildBaseItems() {
        val savedMap = receipt?.routes?.associateBy { it.packageName }.orEmpty()
        val installed = catalog.associateBy { it.packageName }
        val merged = catalog + savedMap.keys.filterNot(installed::containsKey).map {
            LocalAppItem(it, it, installed = false, eligible = false)
        }
        baseSavedMap = savedMap
        duplicatedLabels = merged.groupingBy { it.label.trim().lowercase(java.util.Locale.ROOT) }
            .eachCount().filterValues { it > 1 }.keys
        sortedItems = merged.sortedWith(
            compareByDescending<LocalAppItem> { it.packageName in savedMap }.thenBy { it.label.lowercase() }
        )
    }

    private fun tabBackground(selected: Boolean): Drawable {
        fun shape(color: Int) = GradientDrawable().apply {
            cornerRadius = dp(16).toFloat()
            setColor(color)
        }
        val fg = if (selected) selectedFg else primary
        return InsetDrawable(
            RippleDrawable(
                ColorStateList.valueOf((fg and 0x00ffffff) or 0x26000000),
                shape(if (selected) selectedBg else idleBg),
                shape(Color.WHITE),
            ),
            0, dp(6), 0, dp(6),
        )
    }

    private fun styleTab(tab: TextView, selected: Boolean) {
        tab.isSelected = selected
        tab.setTextColor(if (selected) selectedFg else primary)
        tab.setTypeface(null, if (selected) Typeface.BOLD else Typeface.NORMAL)
        tab.background = tabBackground(selected)
        tab.setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
        ViewCompat.setStateDescription(tab, context.getString(
            if (selected) R.string.local_purpose_choice_selected else R.string.not_selected
        ))
    }

    fun update(snapshot: LocalAppRoutes?, apps: List<LocalAppItem>? = null, failed: Boolean = false,
               highlight: String? = null) {
        if (receipt != snapshot) { epoch++; editor?.dismiss() }
        val newProfile = snapshot?.profileId?.takeIf(String::isNotBlank)
        if (newProfile != null && lastConfirmedProfile != null && newProfile != lastConfirmedProfile) {
            onlySaved = false
            highlightPending = null
            suppressSearchUpdate = true
            try { search.text.clear() } finally { suppressSearchUpdate = false }
        }
        if (newProfile != null) lastConfirmedProfile = newProfile
        receipt = snapshot
        readFailed = failed
        busy = false
        if (apps != null) { catalog = apps; catalogReady = true }
        rebuildBaseItems()
        if (highlight != null) {
            onlySaved = true
            highlightPending = highlight
            if (search.text?.isNotEmpty() == true) {
                suppressSearchUpdate = true
                try { search.text.clear() } finally { suppressSearchUpdate = false }
            }
        }
        render()
    }

    fun invalidatePolicy() {
        epoch++
        editor?.dismiss()
        receipt = null
        busy = false
        rebuildBaseItems()
        render()
    }

    private fun render() {
        onBusyChanged(busy)
        switchCategory.isEnabled = !busy
        val snapshot = receipt
        val savedMap = baseSavedMap
        val needle = search.text?.toString()?.trim().orEmpty()
        val filtered = sortedItems.filter {
            (!onlySaved || it.packageName in savedMap) &&
                (needle.isEmpty() || it.label.contains(needle, true) || it.packageName.contains(needle, true) ||
                    savedMap[it.packageName]?.group?.contains(needle, true) == true)
        }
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
        hint.setTextColor(when {
            busy -> secondary
            readFailed || snapshot?.status == "failed" -> errorColor
            snapshot?.status == "pending" || snapshot?.status == "invalid" -> warningColor
            else -> secondary
        })
        search.isEnabled = !busy
        clearSearchButton.isEnabled = !busy
        if (renderedOnlySaved != onlySaved) {
            styleTab(saved, onlySaved)
            styleTab(all, !onlySaved)
            renderedOnlySaved = onlySaved
        }
        val enabled = !busy && !readFailed
        val rows = filtered.map { item ->
            val route = savedMap[item.packageName]
            val showPackage = item.label != item.packageName &&
                (item.label.trim().lowercase(java.util.Locale.ROOT) in duplicatedLabels ||
                    needle.isNotEmpty() && !item.label.contains(needle, true) && item.packageName.contains(needle, true))
            AppRow(item, route, enabled && (snapshot?.canEdit == true && item.installed && item.eligible ||
                snapshot?.canRestore == true && route != null), showPackage)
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
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(R.string.local_purpose_save_apply) { _, _ ->
                    if (epoch == version && receipt?.sameVersion(snapshot) == true && !busy) {
                        busy = true
                        render()
                        save(snapshot, item.packageName, group, false)
                    }
                }.show()
        }
        editor = showProxyChoiceSheet(context, item.label,
            candidates.map { it.ifEmpty { context.getString(R.string.local_app_follow) } },
            candidates.indexOf(current), ProxyChoiceSheetOptions(
                explanation = context.getString(R.string.local_app_policy_help),
                searchHint = R.string.local_purpose_target_search,
                disabled = disabled,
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
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.local_purpose_save_apply) { _, _ ->
                if (epoch == version && receipt?.sameVersion(snapshot) == true && canReset) {
                    busy = true
                    render()
                    save(snapshot, "", "", true)
                }
            }.show()
    }

    private data class AppRow(val item: LocalAppItem, val route: LocalAppRoute?, val enabled: Boolean, val showPackage: Boolean)
    private inner class Rows : ListAdapter<AppRow, Holder>(object : DiffUtil.ItemCallback<AppRow>() {
        override fun areItemsTheSame(old: AppRow, new: AppRow) = old.item.packageName == new.item.packageName
        override fun areContentsTheSame(old: AppRow, new: AppRow) = old == new
    }) {
        override fun onCreateViewHolder(parent: ViewGroup, type: Int) = Holder()
        override fun onBindViewHolder(holder: Holder, position: Int) {
            val row = getItem(position)
            val item = row.item
            val route = row.route
            holder.name.text = item.label
            holder.detail.text = if (row.showPackage) item.packageName else ""
            holder.detail.visibility = if (row.showPackage) VISIBLE else GONE
            val state = when {
                !item.installed -> R.string.local_app_uninstalled
                !item.eligible -> R.string.local_app_unverified
                route?.status == "applied" -> R.string.local_app_applied
                route?.status == "pending" -> R.string.local_app_pending
                route?.status == "invalid" -> R.string.local_app_reselect
                route?.status == "inactive" -> R.string.local_app_inactive
                else -> null
            }
            val lineText = listOfNotNull(route?.group?.takeIf(String::isNotBlank), state?.let(context::getString)).joinToString(" · ")
            holder.line.text = lineText
            holder.line.visibility = if (lineText.isEmpty()) GONE else VISIBLE
            holder.line.setTextColor(when {
                !item.installed || !item.eligible -> secondary
                route?.status == "applied" -> successColor
                route?.status == "pending" || route?.status == "invalid" -> warningColor
                else -> secondary
            })
            holder.bindIcon(item)
            holder.icon.alpha = if (row.enabled) 1f else .7f
            holder.root.alpha = 1f
            holder.root.isEnabled = row.enabled
            holder.root.isClickable = row.enabled
            holder.arrow.visibility = if (row.enabled) View.VISIBLE else View.INVISIBLE
            holder.root.contentDescription = listOfNotNull(item.label, item.packageName.takeIf { row.showPackage },
                lineText.takeIf(String::isNotBlank)).joinToString(", ")
            holder.root.setOnClickListener(if (row.enabled) View.OnClickListener { choose(item) } else null)
        }
        override fun onViewRecycled(holder: Holder) {
            holder.clearIconJob()
            super.onViewRecycled(holder)
        }
    }

    private val iconCache = android.util.LruCache<String, Drawable.ConstantState>(32)
    private inner class Holder : RecyclerView.ViewHolder(LinearLayout(context)) {
        val root = itemView as LinearLayout
        val icon = ImageView(context)
        val name = text(15f, primary).apply {
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val detail = text(12f, secondary).apply {
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val line = text(12f, secondary).apply {
            setPaddingRelative(0, dp(2), 0, 0)
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val arrow = ImageView(context).apply {
            setImageResource(R.drawable.ic_home_chevron)
            imageTintList = ColorStateList.valueOf(secondary)
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        private var key: String? = null
        private var iconJob: kotlinx.coroutines.Job? = null
        init {
            root.layoutParams = RecyclerView.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
            root.orientation = HORIZONTAL
            root.gravity = Gravity.CENTER_VERTICAL
            root.minimumHeight = dp(64)
            root.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
            root.setPaddingRelative(dp(6), dp(8), dp(6), dp(8))
            root.setBackgroundResource(R.drawable.bg_home_card_press)
            icon.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            icon.scaleType = ImageView.ScaleType.FIT_CENTER
            root.addView(icon, LayoutParams(dp(32), dp(32)).apply {
                marginStart = dp(2)
                marginEnd = dp(12)
            })
            val words = LinearLayout(context).apply {
                orientation = VERTICAL
                addView(name, LayoutParams(-1, -2))
                addView(detail, LayoutParams(-1, -2))
                addView(line, LayoutParams(-1, -2))
            }
            root.addView(words, LayoutParams(0, -2, 1f))
            root.addView(arrow, LayoutParams(dp(18), dp(18)).apply { marginStart = dp(8) })
        }
        fun clearIconJob() {
            iconJob?.cancel()
            iconJob = null
        }
        fun bindIcon(item: LocalAppItem) {
            clearIconJob()
            key = item.packageName
            if (!item.installed) {
                icon.setPadding(dp(4), dp(4), dp(4), dp(4))
                icon.imageTintList = ColorStateList.valueOf(secondary)
                icon.setImageResource(R.drawable.ic_baseline_apps)
                return
            }
            icon.setPadding(0, 0, 0, 0)
            icon.imageTintList = null
            val cached = iconCache.get(item.packageName)?.newDrawable(resources)
            icon.setImageDrawable(cached)
            if (cached != null) return
            iconJob = scope.launch(Dispatchers.Main) {
                val drawable = withContext(Dispatchers.IO) {
                    runCatching { context.packageManager.getApplicationIcon(item.packageName) }.getOrNull()
                }
                if (key == item.packageName) {
                    drawable?.constantState?.let { iconCache.put(item.packageName, it) }
                    if (drawable != null) {
                        icon.setImageDrawable(drawable)
                    } else {
                        icon.setPadding(dp(4), dp(4), dp(4), dp(4))
                        icon.imageTintList = ColorStateList.valueOf(secondary)
                        icon.setImageResource(R.drawable.ic_baseline_apps)
                    }
                }
            }
        }
    }
    private fun text(size: Float, color: Int) = TextView(context).apply { textSize = size; setTextColor(color) }
    private fun dp(n: Int) = (n * resources.displayMetrics.density).roundToInt()
}
