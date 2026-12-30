package com.github.kr328.clash.design.component

import android.app.Dialog
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.RippleDrawable
import android.graphics.Typeface
import android.text.Editable
import android.text.TextWatcher
import android.view.inputmethod.EditorInfo
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.BaseAdapter
import android.widget.HorizontalScrollView
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.ListView
import android.widget.EditText
import android.widget.TextView
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import androidx.appcompat.content.res.AppCompatResources
import androidx.core.view.ViewCompat
import androidx.core.widget.NestedScrollView
import androidx.core.widget.TextViewCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.model.CustomWebsiteRoute
import com.github.kr328.clash.design.model.CompactActionGeometry
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeBrowse
import com.github.kr328.clash.design.model.LocalPurposeFilter
import com.github.kr328.clash.design.model.LocalPurposeRouteState
import com.github.kr328.clash.design.model.LocalPurposeTargets
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.design.model.LocalPurposeSection
import com.github.kr328.clash.design.model.LocalPurposeWebsites
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.limitReadableWidth
import kotlin.math.roundToInt
import kotlin.math.ceil

/** Configure only actual targets offered by the active profile API. Opening never mutates anything. */
internal class LocalPurposeRouteSheet(
    private val context: Context,
    private val refresh: () -> Unit,
    private val save: (LocalPurposeRoutes, String, String) -> Unit,
    private val restoreOnly: Boolean = false,
    private val fullPage: Boolean = false,
    private val onBusyChanged: (Boolean) -> Unit = {},
) {
    private val dialog = if (fullPage) null else AppBottomSheetDialog(context)
    private val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val density = context.resources.displayMetrics.density
    private var current: LocalPurposeRoutes? = null
    private var busy = true
    private var failed = false
    private var sending = false
    val savePending: Boolean get() = sending
    private var pendingPurpose: String? = null
    private var highlightedPurpose: String? = null
    private var lastResetReceipt = false
    private var targets: LocalPurposeTargets? = null
    private var suppressSearchUpdate = false
    private var editorOpen = false
    private var editorVersion = 0L
    private var activeEditor: Dialog? = null

    private fun beginEditor(): Long {
        editorOpen = true
        editorVersion += 1L
        return editorVersion
    }

    private fun finishEditor(version: Long) {
        if (editorVersion == version) {
            editorOpen = false
            activeEditor = null
        }
    }

    private fun dismissEditor() {
        val editor = activeEditor
        finishEditor(editorVersion)
        editorVersion += 1L
        editor?.dismiss()
    }
    private val body = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        isFocusableInTouchMode = true
        val inset = resources.getDimensionPixelSize(R.dimen.ui_page_inset)
        setPaddingRelative(inset, dp(4), inset, inset)
    }

    private var filter = LocalPurposeFilter.Common
    private var catalogOpen = fullPage
    private val displayRows = mutableListOf<DisplayRow>()
    private val customItemIds = linkedMapOf<String, Long>()
    private var nextCustomItemId = 1000L
    private val labels by lazy { LocalPurposeKind.values().associateWith { purposeLabel(it) } }
    private val selectedBg = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val selectedFg = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val idleBg = context.resolveThemedColor(R.attr.colorSubtlePill)
    private val chipViews = linkedMapOf<LocalPurposeFilter, TextView>()
    private val scopeFilters = listOf(LocalPurposeFilter.Configured, LocalPurposeFilter.Common, LocalPurposeFilter.All)
    private var region: LocalPurposeSection? = null
    private val regionViews = linkedMapOf<LocalPurposeSection, TextView>()
    private val siteLabels by lazy {
        LocalPurposeWebsites.entries.associateWith { context.getString(it.label) }
    }
    private var categoryRow: HorizontalScrollView? = null
    private val categoryFilters = LocalPurposeFilter.values().filterNot { it.isScope }

    private sealed class DisplayRow {
        data class Heading(val section: LocalPurposeSection?) : DisplayRow()
        data class Service(val snapshot: LocalPurposeRoutes, val id: String, val purpose: LocalPurposeKind?,
            val title: String, val detail: String, val spokenDetail: String, val enabled: Boolean,
            val highlighted: Boolean, val state: LocalPurposeRouteState, val saving: Boolean) : DisplayRow()
    }

    private val statusView = label("", 14f, primary).apply {
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val search = EditText(context).apply {
        hint = context.getString(if (fullPage) R.string.local_purpose_search_compact else R.string.local_purpose_search_all)
        inputType = android.text.InputType.TYPE_CLASS_TEXT
        imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        if (android.os.Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
        setSingleLine(true)
        isSaveEnabled = false
        setFreezesText(false)
        textSize = 14f
        setTextColor(primary)
        setHintTextColor(secondary)
        minimumHeight = dp(48)
        setPaddingRelative(dp(14), dp(8), dp(14), dp(8))
        if (fullPage) {
            background = null // Parent searchField draws the single soft surface.
            val icon = AppCompatResources.getDrawable(context, R.drawable.ic_ui_search_outline)
            icon?.setBounds(0, 0, dp(20), dp(20))
            setCompoundDrawablesRelative(icon, null, null, null)
            compoundDrawablePadding = dp(8)
            TextViewCompat.setCompoundDrawableTintList(this, ColorStateList.valueOf(secondary))
        } else setBackgroundResource(R.drawable.bg_proxy_soft_row)
        visibility = View.GONE
    }
    private val filters = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        visibility = View.GONE
        // All three scopes stay accessible from the standalone page.
        addView(if (fullPage) scopeTabs() else filterRow(scopeFilters.filter { it != LocalPurposeFilter.Configured }))
        val categories = filterRow(categoryFilters, includeRegions = true)
        categoryRow = categories
        addView(categories)
    }

    private fun selectFilter(kind: LocalPurposeFilter, section: LocalPurposeSection? = if (kind.isScope) null else region) {
        if (busy) return
        filter = kind
        region = section
        if (kind.isScope && section == null) categoryRow?.scrollTo(0, 0)
        highlightedPurpose = null
        lastResetReceipt = false
        clearSearch()
        render()
        if (displayRows.isNotEmpty()) list.setSelection(0)
    }

    private fun clearSearch() {
        if (search.text?.isNotEmpty() != true) return
        suppressSearchUpdate = true
        try { search.setText("") } finally { suppressSearchUpdate = false }
    }

    private fun chip(title: String, flexible: Boolean = false) = TextView(context).apply {
        text = title
        textSize = 13f
        gravity = Gravity.CENTER
        minimumHeight = dp(48)
        minimumWidth = dp(48)
        if (!flexible) setSingleLine(true)
        isFocusable = true
    }

    private fun newChip(kind: LocalPurposeFilter, flexible: Boolean = false) =
        chip(context.getString(filterLabel(kind)), flexible).apply {
            setOnClickListener { selectFilter(kind) }
            chipViews[kind] = this
        }

    private fun scopeTabs() = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        scopeFilters.forEachIndexed { index, kind ->
            addView(newChip(kind, flexible = true), LinearLayout.LayoutParams(0, -2, 1f).apply {
                if (index != scopeFilters.lastIndex) marginEnd = dp(4)
            })
        }
    }

    private fun filterRow(kinds: List<LocalPurposeFilter>, includeRegions: Boolean = false) = HorizontalScrollView(context).apply {
        isHorizontalScrollBarEnabled = false
        overScrollMode = View.OVER_SCROLL_NEVER
        isFillViewport = false
        isHorizontalFadingEdgeEnabled = true
        setFadingEdgeLength(dp(12))
        addView(LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            fun addChip(view: TextView) = addView(view, LinearLayout.LayoutParams(-2, -2).apply {
                marginEnd = dp(4)
            })
            if (includeRegions) {
                for (section in LocalPurposeSection.values()) {
                    val view = chip(sectionLabel(section))
                    view.setOnClickListener {
                        val category = if (filter.isScope) LocalPurposeFilter.All else filter
                        selectFilter(category, section.takeUnless { region == it })
                    }
                    regionViews[section] = view
                    addChip(view)
                }
            }
            for (kind in kinds) addChip(newChip(kind))
        })
    }
    private val titleView = label("", 20f, primary, heading = true)
    private val explanationView = label("", 13f, secondary)
    private val addButton = actionButton(R.string.local_purpose_add) {
        if (!busy && !failed && current?.hasRevision == true) {
            catalogOpen = !catalogOpen
            region = null
            filter = LocalPurposeFilter.Common
            search.setText("")
            render()
        }
    }
    private val customButton = actionButton(if (fullPage) R.string.local_purpose_add_website_compact
        else R.string.local_purpose_add_website, primaryAction = false) { showWebsiteForm() }.apply {
        if (fullPage) {
            val plus = androidx.appcompat.content.res.AppCompatResources.getDrawable(context, R.drawable.ic_home_add_outline)
            plus?.setBounds(0, 0, dp(18), dp(18))
            setCompoundDrawablesRelative(plus, null, null, null)
            compoundDrawablePadding = dp(4)
            background = chipBackground(selected = false, scope = false)
            setPaddingRelative(dp(8), dp(8), dp(8), dp(8))
            TextViewCompat.setCompoundDrawableTintList(this, ColorStateList.valueOf(primary))
            contentDescription = context.getString(R.string.local_purpose_add_website)
        }
    }
    private val clearSearchButton = ImageButton(context).apply {
        setImageResource(R.drawable.ic_baseline_close)
        imageTintList = ColorStateList.valueOf(secondary)
        contentDescription = context.getString(R.string.clear)
        minimumHeight = dp(48)
        minimumWidth = dp(48)
        setPadding(dp(12), dp(12), dp(12), dp(12))
        scaleType = ImageView.ScaleType.CENTER_INSIDE
        val ripple = android.util.TypedValue()
        if (context.theme.resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, ripple, true))
            setBackgroundResource(ripple.resourceId)
        setOnClickListener {
            search.setText("")
        }
        visibility = View.GONE
    }
    private val searchField = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setBackgroundResource(R.drawable.bg_proxy_soft_row)
        if (fullPage) {
            addView(search, LinearLayout.LayoutParams(0, -2, 1f))
            addView(clearSearchButton, LinearLayout.LayoutParams(dp(48), dp(48)))
        }
    }
    private val compactActions = object : LinearLayout(context) {
        init {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            if (fullPage) {
                addView(searchField, LayoutParams(0, -2, 1f))
                addView(customButton, LayoutParams(-2, -2).apply { marginStart = dp(8) })
            }
        }

        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            if (fullPage) {
                // Keep enough editable width with the clear control reserved,
                // so typing the first character does not make the header jump.
                val fontScale = resources.configuration.fontScale.coerceAtLeast(1f)
                val searchWidth = ceil(dp(144) * fontScale).toInt() + dp(48)
                val websiteWidth = (ceil(customButton.paint.measureText(customButton.text.toString())).toInt() +
                    customButton.compoundPaddingLeft + customButton.compoundPaddingRight).coerceAtLeast(dp(48))
                val actions = if (customButton.visibility == View.VISIBLE) listOf(searchWidth, websiteWidth)
                    else listOf(searchWidth)
                val horizontal = MeasureSpec.getMode(widthMeasureSpec) != MeasureSpec.UNSPECIFIED &&
                    CompactActionGeometry.fits(MeasureSpec.getSize(widthMeasureSpec), actions, dp(8))
                orientation = if (horizontal) HORIZONTAL else VERTICAL
                (searchField.layoutParams as LayoutParams).apply {
                    width = if (horizontal) 0 else -1
                    weight = if (horizontal) 1f else 0f
                }
                (customButton.layoutParams as LayoutParams).apply {
                    width = if (horizontal) -2 else -1
                    marginStart = if (horizontal) dp(8) else 0
                    topMargin = if (horizontal) 0 else dp(4)
                }
            }
            super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        }
    }
    private val resetButton = actionButton(R.string.local_purpose_reset_all, primaryAction = false) { confirmResetAll() }

    private val secondaryActions = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        if (!fullPage) {
            addView(customButton, LinearLayout.LayoutParams(0, -2, 1f))
            addView(resetButton, LinearLayout.LayoutParams(0, -2, 1f))
        }
    }

    private fun actionButton(textRes: Int, primaryAction: Boolean = true, action: () -> Unit) = TextView(context).apply {
        setText(textRes)
        textSize = 14f
        setTextColor(if (primaryAction) selectedFg else primary)
        gravity = Gravity.CENTER
        minimumHeight = dp(48)
        minimumWidth = dp(48)
        isFocusable = true
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        background = chipBackground(primaryAction, !primaryAction)
        setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
        setOnClickListener { action() }
    }

    private val emptyView = label("", 14f, secondary).apply {
        visibility = View.GONE
        if (fullPage) {
            gravity = Gravity.CENTER
            setPaddingRelative(dp(12), dp(12), dp(12), dp(12))
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
    }
    private val refreshButton = ImageButton(context).apply {
        minimumHeight = dp(48)
        minimumWidth = dp(48)
        setImageResource(R.drawable.ic_home_sync_outline)
        imageTintList = ColorStateList.valueOf(primary)
        setPadding(dp(12), dp(12), dp(12), dp(12))
        contentDescription = context.getString(R.string.local_purpose_refresh)
        scaleType = ImageView.ScaleType.CENTER_INSIDE
        isFocusable = true
        val ripple = android.util.TypedValue()
        if (context.theme.resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, ripple, true))
            setBackgroundResource(ripple.resourceId)
        setOnClickListener { requestRefresh() }
    }

    fun requestRefresh() {
        if (busy) return
        busy = true
        render()
        refresh()
    }

    /** Fixed icon and chevron; the name and saved receipt wrap at large font scales. */
    private inner class ServiceRow : LinearLayout(context) {
        private val icon = PurposeServiceIcon(context)
        private val title = label("", 15f, primary).apply {
            setPaddingRelative(0, 0, 0, 0)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        private val detail = label("", 13f, secondary).apply {
            setPaddingRelative(0, dp(3), 0, 0)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        private val chevron = ImageView(context).apply {
            setImageResource(R.drawable.ic_home_chevron)
            imageTintList = ColorStateList.valueOf(secondary)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        init {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(56)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
            setPaddingRelative(dp(6), dp(6), dp(6), dp(6))
            addView(icon, LayoutParams(dp(32), dp(32)).apply {
                marginStart = dp(2)
                marginEnd = dp(12)
            })
            addView(LinearLayout(context).apply {
                orientation = VERTICAL
                addView(title, LayoutParams(-1, -2))
                addView(detail, LayoutParams(-1, -2))
            }, LayoutParams(0, -2, 1f))
            addView(chevron, LayoutParams(dp(18), dp(18)).apply { marginStart = dp(8) })
        }
        fun bind(row: DisplayRow.Service) {
            icon.bind(row.purpose, row.id)
            title.text = row.title
            title.typeface = if (row.highlighted) Typeface.DEFAULT_BOLD
                else Typeface.create("sans-serif-medium", Typeface.NORMAL)
            detail.text = row.detail
            detail.setTextColor(when {
                row.saving -> secondary
                row.state == LocalPurposeRouteState.Loaded ->
                    context.resolveThemedColor(R.attr.colorStatusSuccess)
                row.state in setOf(LocalPurposeRouteState.Reselect, LocalPurposeRouteState.Pending) ->
                    context.resolveThemedColor(R.attr.colorStatusWarning)
                row.state == LocalPurposeRouteState.Unverified ->
                    context.resolveThemedColor(R.attr.colorStatusError)
                else -> secondary
            })
            background = if (row.highlighted) GradientDrawable().apply {
                cornerRadius = dp(16).toFloat()
                setColor(idleBg)
                setStroke(dp(1).coerceAtLeast(1), secondary)
            } else null
            ViewCompat.setStateDescription(this, if (row.highlighted)
                context.getString(R.string.local_purpose_saved_highlight) else null)
            chevron.visibility = if (row.enabled) View.VISIBLE else View.INVISIBLE
            contentDescription = "${row.title}, ${row.spokenDetail}"
            // Keep read-only receipt text legible; the missing chevron and
            // disabled interaction convey non-editability without dimming text.
            icon.alpha = if (row.enabled) 1f else .7f
            alpha = 1f
            isEnabled = row.enabled
        }
    }

    private val catalogAdapter = object : BaseAdapter() {
        override fun getCount() = displayRows.size
        override fun getItem(position: Int) = displayRows[position]
        override fun getItemId(position: Int): Long = when (val row = getItem(position)) {
            is DisplayRow.Heading -> -1L - (row.section?.ordinal ?: LocalPurposeSection.values().size)
            is DisplayRow.Service -> row.purpose?.ordinal?.toLong() ?: customItemIds.getOrPut(row.id) { nextCustomItemId++ }
        }
        override fun hasStableIds() = true
        override fun getViewTypeCount() = 2
        override fun getItemViewType(position: Int) = if (getItem(position) is DisplayRow.Heading) 0 else 1
        override fun areAllItemsEnabled() = false
        override fun isEnabled(position: Int) = (getItem(position) as? DisplayRow.Service)?.enabled == true

        override fun getView(position: Int, convertView: View?, parent: ViewGroup): View = when (val row = getItem(position)) {
            is DisplayRow.Heading -> ((convertView as? TextView) ?: label("", 13f, secondary, heading = true)).apply {
                text = row.section?.let(::sectionLabel) ?: context.getString(R.string.local_purpose_custom_websites)
                setPaddingRelative(dp(6), dp(10), dp(6), dp(4))
            }
            is DisplayRow.Service -> ((convertView as? ServiceRow) ?: ServiceRow()).apply { bind(row) }
        }
    }
    private val list = object : ListView(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            if (fullPage) {
                super.onMeasure(widthMeasureSpec, heightMeasureSpec)
                return
            }
            // Title/search/filter stay visible while ListView recycles long catalogs.
            val cap = dp((resources.configuration.screenHeightDp * .52f).roundToInt().coerceAtLeast(120))
            val available = if (View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.UNSPECIFIED) cap
                else View.MeasureSpec.getSize(heightMeasureSpec).coerceAtMost(cap)
            super.onMeasure(widthMeasureSpec,
                View.MeasureSpec.makeMeasureSpec(available, View.MeasureSpec.AT_MOST))
        }
    }.apply {
        adapter = catalogAdapter
        divider = null
        clipToPadding = false
        isNestedScrollingEnabled = true
        setOnItemClickListener { _, _, position, id ->
            val row = displayRows.getOrNull(position) as? DisplayRow.Service
            if (row != null && row.enabled && id == catalogAdapter.getItemId(position)) choose(row.snapshot, row.id, row.purpose)
        }
        visibility = View.GONE
    }

    init {
        body.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) { dismissEditor() }
        })
        val controls = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        if (!fullPage) controls.addView(LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(titleView,
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(refreshButton, LinearLayout.LayoutParams(dp(48), dp(48)))
        })
        if (fullPage) {
            controls.addView(compactActions, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(2) })
        } else {
            controls.addView(explanationView)
            controls.addView(addButton)
            controls.addView(secondaryActions)
        }
        statusView.setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
        statusView.setBackgroundResource(R.drawable.bg_proxy_soft_row)
        controls.addView(statusView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(4); bottomMargin = dp(6) })
        if (!fullPage) controls.addView(search, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT).apply { setMargins(0, dp(4), 0, dp(4)) })
        controls.addView(filters)
        if (fullPage) {
            explanationView.apply { textSize = 12f; setPaddingRelative(dp(6), 0, dp(6), dp(6)) }
            controls.addView(explanationView)
        }
        controls.addView(emptyView)
        if (fullPage) {
            // On a small screen or with the keyboard, these controls can scroll
            // independently; leave a usable viewport for the service list.
            body.addView(com.github.kr328.clash.design.view.ProxyControlsScrollView(context).apply {
                isVerticalScrollBarEnabled = false
                addView(controls)
            }, LinearLayout.LayoutParams(-1, -2))
            body.addView(list, LinearLayout.LayoutParams(-1, 0, 1f))
        } else {
            body.addView(controls)
            body.addView(list, LinearLayout.LayoutParams(-1, -2))
        }
        search.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) {
                clearSearchButton.visibility = if (s.isNullOrEmpty()) View.GONE else View.VISIBLE
                if (!suppressSearchUpdate) {
                    highlightedPurpose = null
                    if (lastResetReceipt) {
                        lastResetReceipt = false
                        render() // Also clears a stale reset banner.
                        if (displayRows.isNotEmpty()) list.setSelection(0)
                    } else renderRows(resetPosition = true)
                }
            }
        })
        search.setOnEditorActionListener { view, action, _ ->
            if (action != EditorInfo.IME_ACTION_SEARCH) false else {
                val keyboard = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? android.view.inputmethod.InputMethodManager
                keyboard?.hideSoftInputFromWindow(view.windowToken, 0)
                true
            }
        }
    }

    val isShowing: Boolean get() = if (fullPage) body.isAttachedToWindow else dialog?.isShowing == true

    private fun dp(value: Int) = (value * density).roundToInt()

    fun pageContent(): View {
        check(fullPage && !restoreOnly)
        render()
        body.limitReadableWidth()
        return body
    }

    fun show() {
        val dialog = requireNotNull(dialog)
        render()
        body.limitReadableWidth()
        dialog.setContentView(NestedScrollView(context).apply { addView(body) })
        dialog.window?.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
            android.view.WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
        dialog.show()
        body.requestFocus()
    }

    fun dismiss() { dismissEditor(); dialog?.dismiss() }

    /** Called only with a verified save receipt by the activity; ordinary refresh has no focus request. */
    fun update(snapshot: LocalPurposeRoutes, savedPurpose: String? = null) {
        val previous = current
        val changedProfile = previous != null && previous.profileId != snapshot.profileId
        // Ignore late picker selections after a concurrent profile/revision change.
        if (previous != null && (!snapshot.sameRevision(previous) ||
                previous.status != snapshot.status || previous.selectableGroups != snapshot.selectableGroups)) {
            dismissEditor()
            if (previous.revision != snapshot.revision || changedProfile) {
                highlightedPurpose = null
                lastResetReceipt = false
            }
        }
        if (changedProfile || savedPurpose != null) {
            region = null
            categoryRow?.scrollTo(0, 0)
        }
        if (fullPage && (previous == null || changedProfile)) {
            filter = if (hasConfigured(snapshot)) LocalPurposeFilter.Configured else LocalPurposeFilter.Common
            highlightedPurpose = null
            lastResetReceipt = false
            clearSearch()
        } else if (previous == null && !restoreOnly && snapshot.hasRevision && !hasConfigured(snapshot)) {
            catalogOpen = true
        }
        if (fullPage && savedPurpose != null) {
            clearSearch()
            val exists = snapshot.group(savedPurpose).isNotEmpty()
            lastResetReceipt = !exists
            highlightedPurpose = savedPurpose.takeIf { exists || LocalPurposeKind.fromWire(it) != null }
            filter = if (exists || highlightedPurpose == null) LocalPurposeFilter.Configured else LocalPurposeFilter.All
        }
        busy = false
        sending = false
        pendingPurpose = null
        failed = false
        if (targets == null || previous != snapshot) targets = LocalPurposeTargets(snapshot, restoreOnly)
        customItemIds.keys.removeAll { it !in snapshot.customRoutes && LocalPurposeWebsites.find(it) == null }
        current = snapshot
        render()
        if (fullPage && savedPurpose != null) {
            val row = displayRows.indexOfFirst { it is DisplayRow.Service && it.id == highlightedPurpose }
            if (row >= 0) list.setSelectionFromTop(row, dp(4))
            else if (displayRows.isNotEmpty()) list.setSelection(0)
        } else if (changedProfile && displayRows.isNotEmpty()) list.setSelection(0)
    }

    fun showFailure() {
        dismissEditor()
        busy = false
        sending = false
        pendingPurpose = null
        failed = true
        // Preserve last-known rows as read-only; never allow stale writes.
        current = current?.copy(status = LocalPurposeStatus.Failed, failure = null)
        targets = current?.let { LocalPurposeTargets(it, restoreOnly) }
        render()
    }

    val canResetAll: Boolean get() = !busy && !failed && !editorOpen && current?.canResetAll == true
    fun requestResetAll() { if (canResetAll) confirmResetAll() }
    companion object {
        internal fun purposeLabelRes(purpose: LocalPurposeKind): Int = when (purpose) {
        LocalPurposeKind.Google -> R.string.route_google
        LocalPurposeKind.AI -> R.string.local_purpose_service_ai
        LocalPurposeKind.Streaming -> R.string.local_purpose_service_streaming
        LocalPurposeKind.OpenAI -> R.string.local_purpose_service_openai
        LocalPurposeKind.Claude -> R.string.local_purpose_service_claude
        LocalPurposeKind.Gemini -> R.string.local_purpose_service_gemini
        LocalPurposeKind.YouTube -> R.string.local_purpose_service_youtube
        LocalPurposeKind.Netflix -> R.string.local_purpose_service_netflix
        LocalPurposeKind.DisneyPlus -> R.string.local_purpose_service_disneyplus
        LocalPurposeKind.Bilibili -> R.string.local_purpose_service_bilibili
        LocalPurposeKind.Douyin -> R.string.local_purpose_service_douyin
        LocalPurposeKind.Baidu -> R.string.local_purpose_service_baidu
        LocalPurposeKind.TencentVideo -> R.string.local_purpose_service_tencent_video
        LocalPurposeKind.TencentSocial -> R.string.local_purpose_service_tencent_social
        LocalPurposeKind.Hongguo -> R.string.local_purpose_service_hongguo
        LocalPurposeKind.DeepSeek -> R.string.local_purpose_service_deepseek
        LocalPurposeKind.Alibaba -> R.string.local_purpose_service_alibaba
        LocalPurposeKind.Iqiyi -> R.string.local_purpose_service_iqiyi
        LocalPurposeKind.Youku -> R.string.local_purpose_service_youku
        LocalPurposeKind.Migu -> R.string.local_purpose_service_migu
        LocalPurposeKind.Netease -> R.string.local_purpose_service_netease
        LocalPurposeKind.Xiaohongshu -> R.string.local_purpose_service_xiaohongshu
        LocalPurposeKind.Microsoft -> R.string.local_purpose_service_microsoft
        LocalPurposeKind.Apple -> R.string.local_purpose_service_apple
        LocalPurposeKind.GitHub -> R.string.local_purpose_service_github
        LocalPurposeKind.GitLab -> R.string.local_purpose_service_gitlab
        LocalPurposeKind.HuggingFace -> R.string.local_purpose_service_huggingface
        LocalPurposeKind.Perplexity -> R.string.local_purpose_service_perplexity
        LocalPurposeKind.Grok -> R.string.local_purpose_service_grok
        LocalPurposeKind.Mistral -> R.string.local_purpose_service_mistral
        LocalPurposeKind.Poe -> R.string.local_purpose_service_poe
        LocalPurposeKind.Cursor -> R.string.local_purpose_service_cursor
        LocalPurposeKind.Telegram -> R.string.local_purpose_service_telegram
        LocalPurposeKind.WhatsApp -> R.string.local_purpose_service_whatsapp
        LocalPurposeKind.Facebook -> R.string.local_purpose_service_facebook
        LocalPurposeKind.Instagram -> R.string.local_purpose_service_instagram
        LocalPurposeKind.X -> R.string.local_purpose_service_x_twitter
        LocalPurposeKind.Reddit -> R.string.local_purpose_service_reddit
        LocalPurposeKind.Discord -> R.string.local_purpose_service_discord
        LocalPurposeKind.Signal -> R.string.local_purpose_service_signal
        LocalPurposeKind.LinkedIn -> R.string.local_purpose_service_linkedin
        LocalPurposeKind.TikTok -> R.string.local_purpose_service_tiktok
        LocalPurposeKind.Spotify -> R.string.local_purpose_service_spotify
        LocalPurposeKind.Twitch -> R.string.local_purpose_service_twitch
        LocalPurposeKind.PrimeVideo -> R.string.local_purpose_service_prime_video
        LocalPurposeKind.HboMax -> R.string.local_purpose_service_hbo_max
        LocalPurposeKind.Hulu -> R.string.local_purpose_service_hulu
        LocalPurposeKind.Steam -> R.string.local_purpose_service_steam
        LocalPurposeKind.Epic -> R.string.local_purpose_service_epic
        LocalPurposeKind.Xbox -> R.string.local_purpose_service_xbox
        LocalPurposeKind.PlayStation -> R.string.local_purpose_service_playstation
        LocalPurposeKind.Nintendo -> R.string.local_purpose_service_nintendo
        LocalPurposeKind.Zoom -> R.string.local_purpose_service_zoom
        LocalPurposeKind.Slack -> R.string.local_purpose_service_slack
        LocalPurposeKind.Notion -> R.string.local_purpose_service_notion
        LocalPurposeKind.Dropbox -> R.string.local_purpose_service_dropbox
        LocalPurposeKind.Amazon -> R.string.local_purpose_service_amazon
        LocalPurposeKind.Ebay -> R.string.local_purpose_service_ebay
        LocalPurposeKind.PayPal -> R.string.local_purpose_service_paypal
        LocalPurposeKind.Wikipedia -> R.string.local_purpose_service_wikipedia
        LocalPurposeKind.Qwen -> R.string.local_purpose_service_qwen
        LocalPurposeKind.Kimi -> R.string.local_purpose_service_kimi
        LocalPurposeKind.Doubao -> R.string.local_purpose_service_doubao
        LocalPurposeKind.Yuanbao -> R.string.local_purpose_service_yuanbao
        LocalPurposeKind.Zhipu -> R.string.local_purpose_service_zhipu
        LocalPurposeKind.Kuaishou -> R.string.local_purpose_service_kuaishou
        LocalPurposeKind.Weibo -> R.string.local_purpose_service_weibo
        LocalPurposeKind.Zhihu -> R.string.local_purpose_service_zhihu
        LocalPurposeKind.Douban -> R.string.local_purpose_service_douban
        LocalPurposeKind.MangoTV -> R.string.local_purpose_service_mango_tv
        LocalPurposeKind.QQMusic -> R.string.local_purpose_service_qq_music
        LocalPurposeKind.Kugou -> R.string.local_purpose_service_kugou
        LocalPurposeKind.Kuwo -> R.string.local_purpose_service_kuwo
        LocalPurposeKind.Jd -> R.string.local_purpose_service_jd
        LocalPurposeKind.Pinduoduo -> R.string.local_purpose_service_pinduoduo
        LocalPurposeKind.Meituan -> R.string.local_purpose_service_meituan
        LocalPurposeKind.Eleme -> R.string.local_purpose_service_eleme
        LocalPurposeKind.Alipay -> R.string.local_purpose_service_alipay
        LocalPurposeKind.Amap -> R.string.local_purpose_service_amap
        LocalPurposeKind.Didi -> R.string.local_purpose_service_didi
        LocalPurposeKind.Ctrip -> R.string.local_purpose_service_ctrip
        LocalPurposeKind.Fliggy -> R.string.local_purpose_service_fliggy
        LocalPurposeKind.Railway -> R.string.local_purpose_service_railway_12306
        LocalPurposeKind.Wps -> R.string.local_purpose_service_wps
        LocalPurposeKind.Feishu -> R.string.local_purpose_service_feishu
        LocalPurposeKind.Dingtalk -> R.string.local_purpose_service_dingtalk
        LocalPurposeKind.TencentMeeting -> R.string.local_purpose_service_tencent_meeting
        LocalPurposeKind.AliDrive -> R.string.local_purpose_service_alicloud_drive
        LocalPurposeKind.Quark -> R.string.local_purpose_service_quark
        LocalPurposeKind.Xunlei -> R.string.local_purpose_service_xunlei
        LocalPurposeKind.Huawei -> R.string.local_purpose_service_huawei
        LocalPurposeKind.Xiaomi -> R.string.local_purpose_service_xiaomi
        }
    }

    private fun purposeLabel(purpose: LocalPurposeKind) = context.getString(purposeLabelRes(purpose))

    private fun sectionLabel(section: LocalPurposeSection): String = context.getString(when (section) {
        LocalPurposeSection.Domestic -> R.string.local_purpose_section_domestic
        LocalPurposeSection.HongKong -> R.string.local_purpose_section_hong_kong
        LocalPurposeSection.Overseas -> R.string.local_purpose_section_overseas
    })

    private fun statusLabel(status: LocalPurposeStatus): Int = when (status) {
        LocalPurposeStatus.Unavailable -> R.string.local_purpose_status_unavailable
        LocalPurposeStatus.Unsupported -> R.string.local_purpose_status_unsupported
        LocalPurposeStatus.Pending -> R.string.local_purpose_status_pending
        LocalPurposeStatus.Applied -> R.string.local_purpose_status_applied
        LocalPurposeStatus.Inactive -> R.string.local_purpose_status_inactive
        LocalPurposeStatus.Invalid -> R.string.local_purpose_status_invalid
        LocalPurposeStatus.FollowSubscription -> R.string.local_purpose_status_follow
        LocalPurposeStatus.Conflict -> R.string.local_purpose_status_conflict
        LocalPurposeStatus.Failed -> R.string.local_purpose_status_failed
    }

    private fun label(text: CharSequence, size: Float, color: Int, heading: Boolean = false) =
        TextView(context).apply {
            this.text = text
            textSize = size
            setTextColor(color)
            setPaddingRelative(dp(6), dp(6), dp(6), dp(6))
            if (heading) {
                setTypeface(Typeface.DEFAULT, Typeface.BOLD)
                ViewCompat.setAccessibilityHeading(this, true)
            }
        }

    private fun filterLabel(filter: LocalPurposeFilter): Int = when (filter) {
        LocalPurposeFilter.Common -> R.string.local_purpose_filter_common
        LocalPurposeFilter.Configured -> R.string.local_purpose_filter_configured
        LocalPurposeFilter.All -> R.string.local_purpose_filter_all
        LocalPurposeFilter.Banks -> R.string.local_purpose_filter_banks
        LocalPurposeFilter.Websites -> R.string.local_purpose_filter_websites
        LocalPurposeFilter.AI -> R.string.local_purpose_filter_ai
        LocalPurposeFilter.Media -> R.string.local_purpose_filter_media
        LocalPurposeFilter.Social -> R.string.local_purpose_filter_social
        LocalPurposeFilter.Gaming -> R.string.local_purpose_filter_gaming
        LocalPurposeFilter.Work -> R.string.local_purpose_filter_work
        LocalPurposeFilter.Shopping -> R.string.local_purpose_filter_shopping
        LocalPurposeFilter.Daily -> R.string.local_purpose_filter_daily
    }

    private fun chipBackground(selected: Boolean, scope: Boolean): Drawable {
        fun shape(color: Int) = GradientDrawable().apply {
            cornerRadius = dp(16).toFloat()
            setColor(color)
        }
        val fg = if (selected) selectedFg else primary
        return InsetDrawable(
            RippleDrawable(ColorStateList.valueOf((fg and 0x00ffffff) or 0x26000000),
                shape(if (selected) selectedBg else if (scope) Color.TRANSPARENT else idleBg), shape(Color.WHITE)),
            0, dp(8), 0, dp(8))
    }

    private fun render() {
        val snapshot = current
        val status = when {
            busy -> if (sending) R.string.local_purpose_saving else R.string.loading
            failed -> R.string.local_purpose_status_failed
            snapshot != null && restoreOnly && snapshot.status == LocalPurposeStatus.FollowSubscription &&
                !hasConfigured(snapshot) -> R.string.local_purpose_recovery_cleared
            snapshot?.failure == 4 -> R.string.local_purpose_error_validation
            snapshot?.failure == 5 -> R.string.local_purpose_error_target
            snapshot?.failure == 6 -> R.string.local_purpose_error_storage
            snapshot?.failure == 9 -> R.string.local_purpose_error_reload
            snapshot != null -> statusLabel(snapshot.status)
            else -> R.string.local_purpose_status_unavailable
        }
        statusView.text = context.getString(status)
        // Status text remains authoritative; color is supplementary, never a substitute.
        statusView.setTextColor(when {
            failed || snapshot?.status == LocalPurposeStatus.Failed -> context.resolveThemedColor(R.attr.colorStatusError)
            snapshot?.status in setOf(LocalPurposeStatus.Conflict, LocalPurposeStatus.Invalid,
                LocalPurposeStatus.Pending) && !busy -> context.resolveThemedColor(R.attr.colorStatusWarning)
            else -> secondary
        })
        onBusyChanged(busy)
        refreshButton.isEnabled = !busy
        refreshButton.alpha = if (busy) .55f else 1f
        titleView.setText(if (restoreOnly) R.string.local_purpose_recovery_title else
            R.string.local_purpose_title)
        explanationView.setText(when {
            restoreOnly -> R.string.local_purpose_recovery_explanation
            fullPage -> R.string.local_purpose_compact_explanation
            else -> R.string.local_purpose_explanation
        })
        addButton.setText(if (catalogOpen) R.string.local_purpose_back_configured else R.string.local_purpose_add)
        addButton.visibility = if (!fullPage && !restoreOnly && snapshot?.hasRevision == true) View.VISIBLE else View.GONE
        addButton.isEnabled = !busy && !failed
        addButton.alpha = if (addButton.isEnabled) 1f else .55f
        customButton.visibility = if (!restoreOnly && (fullPage || catalogOpen) && snapshot?.hasRevision == true &&
            snapshot.status != LocalPurposeStatus.Unsupported) View.VISIBLE else View.GONE
        resetButton.visibility = if (!fullPage && !restoreOnly && snapshot != null &&
            snapshot.status != LocalPurposeStatus.Unsupported && hasConfigured(snapshot)) View.VISIBLE else View.GONE
        resetButton.isEnabled = !busy && !failed && snapshot?.canResetAll == true
        resetButton.alpha = if (resetButton.isEnabled) 1f else .55f
        secondaryActions.visibility = if (customButton.visibility == View.VISIBLE || resetButton.visibility == View.VISIBLE)
            View.VISIBLE else View.GONE
        customButton.isEnabled = !busy && !failed && targets?.canAddWebsite == true
        customButton.setText(when {
            (snapshot?.customRoutes?.size ?: 0) >= CustomWebsiteRoute.MAX_ROUTES ->
                if (fullPage) R.string.local_purpose_website_limit_short else R.string.local_purpose_website_limit
            fullPage -> R.string.local_purpose_add_website_compact
            else -> R.string.local_purpose_add_website
        })
        if (fullPage) customButton.contentDescription = context.getString(
            if ((snapshot?.customRoutes?.size ?: 0) >= CustomWebsiteRoute.MAX_ROUTES)
                R.string.local_purpose_website_limit else R.string.local_purpose_add_website)
        customButton.alpha = if (customButton.isEnabled) 1f else .55f
        val normalReceipt = snapshot?.status in setOf(LocalPurposeStatus.FollowSubscription, LocalPurposeStatus.Applied)
        if (fullPage && lastResetReceipt && normalReceipt && !busy && !failed && snapshot?.failure == null) {
            statusView.setText(R.string.local_purpose_reset_saved)
            statusView.setTextColor(context.resolveThemedColor(R.attr.colorStatusSuccess))
        }
        statusView.visibility = if (!restoreOnly && !busy && !failed && normalReceipt &&
            snapshot?.failure == null && !lastResetReceipt) View.GONE else View.VISIBLE
        search.visibility = if (snapshot != null && (fullPage || catalogOpen || hasConfigured(snapshot))) View.VISIBLE else View.GONE
        compactActions.visibility = if (fullPage && snapshot?.hasRevision == true &&
            snapshot.status != LocalPurposeStatus.Unsupported) View.VISIBLE else View.GONE
        search.setHint(when {
            fullPage -> R.string.local_purpose_search_compact
            catalogOpen -> R.string.local_purpose_search_all
            else -> R.string.local_purpose_search
        })
        search.isEnabled = !busy
        clearSearchButton.isEnabled = !busy
        filters.visibility = if (catalogOpen && !restoreOnly && snapshot != null) View.VISIBLE else View.GONE
        renderRows()
    }

    private fun renderRows(resetPosition: Boolean = false) {
        val snapshot = current
        val query = search.text?.toString().orEmpty().trim()
        // Nonempty search is explicitly global, including saved custom
        // websites. Keep the All scope selected while search is active.
        val selectedChips = if (fullPage && query.isNotEmpty()) setOf(LocalPurposeFilter.All)
            else filter.selectedChips(query)
        categoryRow?.visibility = if (filter == LocalPurposeFilter.Configured && query.isEmpty()) View.GONE else View.VISIBLE
        val firstRow = list.firstVisiblePosition
        val anchor = displayRows.getOrNull(firstRow)
        val top = list.getChildAt(0)?.top ?: 0
        val oldRows = displayRows.toList()
        fun updateChip(chip: TextView, selected: Boolean, scope: Boolean) {
            chip.isEnabled = !busy
            if (chip.background == null || chip.isSelected != selected) {
                chip.isSelected = selected
                chip.background = chipBackground(selected, scope)
                chip.setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
                chip.setTextColor(if (selected) selectedFg else primary)
                chip.paint.isFakeBoldText = selected || scope
                ViewCompat.setStateDescription(chip, context.getString(
                    if (selected) R.string.local_purpose_choice_selected else R.string.not_selected
                ))
            }
        }

        val activeRegion = region.takeIf { query.isEmpty() && catalogOpen && !restoreOnly }
        for ((kind, chip) in chipViews) updateChip(chip, kind in selectedChips, kind.isScope)
        for ((section, chip) in regionViews) updateChip(chip, section == activeRegion, false)

        displayRows.clear()
        if (snapshot != null) {
            val scope = if (catalogOpen) filter else LocalPurposeFilter.Configured
            val savedOnly = !catalogOpen || restoreOnly
            val matching = LocalPurposeBrowse.visible(snapshot, scope, query, savedOnly) { labels.getValue(it) }
                .groupBy { it.section }
            val sites = LocalPurposeWebsites.visible(snapshot, scope, query, savedOnly) { siteLabels.getValue(it) }
                .groupBy { it.section }
            for (section in LocalPurposeSection.values()) {
                if (activeRegion != null && section != activeRegion) continue
                val purposes = matching[section].orEmpty()
                val websites = sites[section].orEmpty()
                if (purposes.isEmpty() && websites.isEmpty()) continue
                displayRows.add(DisplayRow.Heading(section))
                for (purpose in purposes) {
                    val group = snapshot.effectiveLocalGroup(purpose)
                    val inherited = snapshot.group(purpose).isEmpty() && group.isNotEmpty()
                    val state = targets?.state(purpose.wireName) ?: LocalPurposeBrowse.state(snapshot, purpose)
                    val saving = sending && pendingPurpose == purpose.wireName
                    val detail = if (saving) context.getString(R.string.local_purpose_saving)
                    else if (failed || snapshot.status in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict,
                        LocalPurposeStatus.Unavailable, LocalPurposeStatus.Unsupported)) {
                        if (group.isEmpty()) context.getString(R.string.local_purpose_unverified_empty)
                        else routeDetail(LocalPurposeRouteState.Unverified, group)
                    } else routeDetail(state, group)
                    // Keep the truthful receipt wording visible, not just spoken to TalkBack.
                    // Loaded means a supplementary rule was loaded, not that a site is reachable.
                    val shown = if (inherited) context.getString(R.string.local_purpose_inherit_from,
                        purposeLabel(requireNotNull(purpose.defaultPurpose)), detail) else detail
                    val spoken = shown
                    displayRows.add(DisplayRow.Service(snapshot, purpose.wireName, purpose, labels.getValue(purpose),
                        shown, spoken, !busy && !failed && canChoose(snapshot, purpose.wireName),
                        highlightedPurpose == purpose.wireName, state, saving))
                }
                for (site in websites) addWebsiteRow(snapshot, site.id, site)
            }
            if (activeRegion == null) {
                val custom = LocalPurposeBrowse.visibleCustom(snapshot, scope, query, savedOnly)
                if (custom.isNotEmpty()) displayRows.add(DisplayRow.Heading(null))
                for (id in custom) addWebsiteRow(snapshot, id, null)
            }
        }
        // Compare only presentation fields: comparing the full snapshot on every
        // row would repeatedly traverse the same up-to-4096 target list.
        val changed = oldRows.size != displayRows.size || oldRows.indices.any { index ->
            val old = oldRows[index]
            val next = displayRows[index]
            when {
                old is DisplayRow.Service && next is DisplayRow.Service ->
                    old.id != next.id || old.title != next.title || old.detail != next.detail ||
                        old.spokenDetail != next.spokenDetail || old.enabled != next.enabled ||
                        old.highlighted != next.highlighted || old.state != next.state || old.saving != next.saving
                else -> old != next
            }
        }
        if (changed) {
            catalogAdapter.notifyDataSetChanged()
            if (!resetPosition && anchor != null) {
                val position = displayRows.indexOfFirst {
                    when {
                        it is DisplayRow.Service && anchor is DisplayRow.Service -> it.id == anchor.id
                        it is DisplayRow.Heading && anchor is DisplayRow.Heading -> it.section == anchor.section
                        else -> false
                    }
                }
                if (position >= 0) list.setSelectionFromTop(position, top)
            }
        }
        if (resetPosition && displayRows.isNotEmpty()) list.setSelection(0)
        list.visibility = if (displayRows.isEmpty()) View.GONE else View.VISIBLE
        val showEmpty = snapshot?.hasRevision == true && displayRows.isEmpty() && !busy && !failed &&
            snapshot.status !in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict, LocalPurposeStatus.Unavailable)
        emptyView.visibility = if (showEmpty) View.VISIBLE else View.GONE
        val atWebsiteLimit = snapshot?.customRoutes?.size == CustomWebsiteRoute.MAX_ROUTES &&
            displayRows.isNotEmpty() && displayRows.none { it is DisplayRow.Service && it.purpose != null }
        val noTargets = !busy && !failed && snapshot?.canEdit == true &&
            (targets?.hasNewTarget == false ||
                (displayRows.isNotEmpty() && displayRows.none { it is DisplayRow.Service && it.enabled }))
        if (noTargets) emptyView.visibility = View.VISIBLE
        emptyView.text = context.getString(when {
            noTargets && atWebsiteLimit -> R.string.local_purpose_website_limit
            noTargets -> R.string.local_purpose_no_target_available
            query.isEmpty() && (!catalogOpen || filter == LocalPurposeFilter.Configured) -> R.string.local_purpose_configured_empty
            else -> R.string.local_purpose_search_empty
        })
    }

    private fun addWebsiteRow(snapshot: LocalPurposeRoutes, id: String, site: LocalPurposeWebsites.Entry?) {
        val host = site?.host ?: CustomWebsiteRoute.host(id) ?: return
        val group = snapshot.customRoutes[id].orEmpty()
        val state = targets?.state(id) ?: LocalPurposeBrowse.state(snapshot, id)
        val saving = sending && pendingPurpose == id
        val status = when {
            saving -> context.getString(R.string.local_purpose_saving)
            failed || snapshot.status in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict,
                LocalPurposeStatus.Unavailable, LocalPurposeStatus.Unsupported) -> if (group.isEmpty())
                    context.getString(R.string.local_purpose_unverified_empty)
                else routeDetail(LocalPurposeRouteState.Unverified, group)
            group.isEmpty() && snapshot.customRoutes.size >= CustomWebsiteRoute.MAX_ROUTES ->
                context.getString(R.string.local_purpose_website_limit_short)
            else -> routeDetail(state, group)
        }
        val title = site?.let { siteLabels.getValue(it) } ?: host
        val detail = if (site == null) status else context.getString(R.string.local_purpose_site_detail, host, status)
        displayRows.add(DisplayRow.Service(snapshot, id, null, title, detail, detail,
            !busy && !failed && canChoose(snapshot, id), highlightedPurpose == id, state, saving))
    }

    private fun routeDetail(state: LocalPurposeRouteState, group: String): String = when (state) {
        LocalPurposeRouteState.Follow -> context.getString(R.string.local_purpose_follow)
        LocalPurposeRouteState.Loaded -> context.getString(R.string.local_purpose_row_loaded, group)
        LocalPurposeRouteState.Pending -> context.getString(R.string.local_purpose_row_pending, group)
        LocalPurposeRouteState.Inactive -> context.getString(R.string.local_purpose_row_inactive, group)
        LocalPurposeRouteState.Reselect -> context.getString(R.string.local_purpose_row_reselect, group)
        LocalPurposeRouteState.Unverified -> context.getString(R.string.local_purpose_row_unverified, group)
    }

    private fun followLabel(snapshot: LocalPurposeRoutes, purpose: LocalPurposeKind): String {
        val parent = purpose.defaultPurpose
        val inherited = snapshot.inheritedGroup(purpose)
        return if (parent != null && inherited.isNotEmpty())
            context.getString(R.string.local_purpose_inherit_from, purposeLabel(parent), inherited)
        else context.getString(R.string.local_purpose_follow)
    }

    private fun followDetail(snapshot: LocalPurposeRoutes, purpose: LocalPurposeKind): String {
        val parent = purpose.defaultPurpose
        val inherited = snapshot.inheritedGroup(purpose)
        return if (parent != null && inherited.isNotEmpty())
            context.getString(R.string.local_purpose_inherit_detail,
                routeDetail(LocalPurposeBrowse.state(snapshot, parent), inherited))
        else context.getString(R.string.local_purpose_follow_detail)
    }

    private fun hasConfigured(snapshot: LocalPurposeRoutes) =
        snapshot.routes.values.any { it.isNotEmpty() } || snapshot.customRoutes.values.any { it.isNotEmpty() }

    private fun targetChoices(snapshot: LocalPurposeRoutes, id: String): List<String> =
        if (current === snapshot || current?.sameRevision(snapshot) == true) targets?.choices(id).orEmpty() else emptyList()

    private fun canChoose(snapshot: LocalPurposeRoutes, id: String): Boolean =
        (current === snapshot || current?.sameRevision(snapshot) == true) && targets?.canChoose(id) == true

    private fun showWebsiteForm() {
        val snapshot = current ?: return
        if (!catalogOpen || busy || failed || editorOpen || targets?.canAddWebsite != true) return
        val version = beginEditor()
        val input = EditText(context).apply {
            hint = context.getString(R.string.local_purpose_website_hint)
            inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_URI or
                android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            if (android.os.Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            setSingleLine(true)
            isSaveEnabled = false
            setFreezesText(false)
            minimumHeight = dp(48)
        }
        val form = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPaddingRelative(dp(24), dp(8), dp(24), dp(12))
            addView(label(context.getString(R.string.local_purpose_website_input_explanation), 13f, secondary))
            addView(input, LinearLayout.LayoutParams(-1, -2))
        }
        val prompt = MaterialAlertDialogBuilder(context)
            .setTitle(R.string.local_purpose_add_website)
            .setView(form)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.local_purpose_select_route, null).create()
        prompt.setOnShowListener {
            prompt.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener {
                if (!isShowing || busy || failed || current?.sameRevision(snapshot) != true) {
                    prompt.dismiss()
                    return@setOnClickListener
                }
                val id = CustomWebsiteRoute.normalizePastedId(input.text?.toString().orEmpty())
                if (id == null) {
                    input.error = context.getString(R.string.local_purpose_website_invalid)
                    return@setOnClickListener
                }
                if (!canChoose(snapshot, id)) {
                    input.error = context.getString(R.string.local_purpose_website_no_target)
                    return@setOnClickListener
                }
                (context.getSystemService(Context.INPUT_METHOD_SERVICE) as? android.view.inputmethod.InputMethodManager)
                    ?.hideSoftInputFromWindow(input.windowToken, 0)
                input.text?.clear() // URL may contain a private query; retain only confirmed hostname.
                finishEditor(version)
                prompt.dismiss()
                choose(snapshot, id, null)
            }
            input.setOnEditorActionListener { _, action, _ ->
                if (action != EditorInfo.IME_ACTION_DONE) false else {
                    prompt.getButton(android.content.DialogInterface.BUTTON_POSITIVE).performClick()
                    true
                }
            }
        }
        // A pasted invalid URL might contain a private subscription token. Never
        // allow that transient input to be captured or persisted as a route.
        prompt.setOnDismissListener { input.text?.clear(); finishEditor(version) }
        activeEditor = prompt
        prompt.window?.addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE)
        prompt.window?.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        prompt.show()
    }

    private fun confirmResetAll() {
        val before = current ?: return
        if (!isShowing || restoreOnly || busy || failed || editorOpen || !before.canResetAll) return
        val version = beginEditor()
        activeEditor = MaterialAlertDialogBuilder(context)
            .setTitle(R.string.local_purpose_reset_all)
            .setMessage(R.string.local_purpose_reset_all_confirm)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.local_purpose_reset_all) { _, _ ->
                submit(before, LocalPurposeRoutes.RESET_ALL, "")
            }.setOnDismissListener { finishEditor(version) }.show()
    }

    private fun submit(before: LocalPurposeRoutes, id: String, group: String) {
        val latest = current ?: return
        if (!isShowing || busy || failed || (restoreOnly && group.isNotEmpty())) return
        if (!latest.sameRevision(before) || !latest.canChange(id, group)) {
            // Refresh read-only; the original selection is not silently rebased.
            busy = true
            render()
            refresh()
            return
        }
        busy = true
        sending = true
        pendingPurpose = id
        highlightedPurpose = null
        lastResetReceipt = false
        render()
        save(latest, id, group)
    }

    private fun choose(snapshot: LocalPurposeRoutes, id: String, purpose: LocalPurposeKind?) {
        if (!isShowing || busy || failed || editorOpen || current?.sameRevision(snapshot) != true || !canChoose(snapshot, id)) return
        val site = LocalPurposeWebsites.find(id)
        val title = purpose?.let(::purposeLabel) ?: site?.let {
            context.getString(R.string.local_purpose_site_detail, siteLabels.getValue(it), it.host)
        } ?: CustomWebsiteRoute.host(id) ?: return
        val choices = targetChoices(snapshot, id)
        val follow = purpose?.let { followLabel(snapshot, it) } ?: context.getString(R.string.local_purpose_follow)
        fun confirm(group: String) {
            if (!isShowing || busy || failed || (restoreOnly && group.isNotEmpty()) ||
                !snapshot.canChange(id, group)) return
            if (current?.sameRevision(snapshot) != true) {
                busy = true
                render()
                refresh()
                return
            }
            val target = group.ifEmpty { follow }
            val reconfirm = group.isNotEmpty() && group == snapshot.group(id) &&
                snapshot.status == LocalPurposeStatus.Invalid
            val version = beginEditor()
            activeEditor = MaterialAlertDialogBuilder(context)
                .setTitle(when {
                    group.isEmpty() -> R.string.local_purpose_restore_title
                    reconfirm -> R.string.local_purpose_reconfirm_title
                    else -> R.string.local_purpose_confirm_title
                })
                .setMessage(context.getString(when {
                    group.isEmpty() -> R.string.local_purpose_restore_confirm
                    reconfirm -> R.string.local_purpose_reconfirm
                    else -> R.string.local_purpose_confirm
                }, title, target))
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(if (group.isEmpty()) R.string.local_purpose_remove else R.string.local_purpose_save_apply) { _, _ ->
                    submit(snapshot, id, group)
                }.setOnDismissListener { finishEditor(version) }.show()
        }
        if (choices == listOf("")) { confirm(""); return }
        val saved = snapshot.group(id)
        val missing = saved.isNotEmpty() && saved !in choices
        val displayed = (if (!restoreOnly && "" !in choices) listOf("") + choices else choices) +
            if (missing) listOf(saved) else emptyList()
        val labels = displayed.map { it.ifEmpty {
            context.getString(R.string.local_purpose_restore_default_label, follow)
        } }
        val subtitles = buildMap {
            val followIndex = displayed.indexOf("")
            if (followIndex >= 0) put(followIndex, purpose?.let { followDetail(snapshot, it) }
                ?: context.getString(R.string.local_purpose_follow_detail))
            if (saved.isNotEmpty()) {
                val selected = displayed.indexOf(saved)
                if (selected >= 0) put(selected, when {
                    missing -> context.getString(R.string.local_purpose_target_saved_unavailable)
                    snapshot.status == LocalPurposeStatus.Invalid && snapshot.canChange(id, saved) ->
                        context.getString(R.string.local_purpose_target_reconfirm)
                    else -> routeDetail(LocalPurposeBrowse.state(snapshot, id), saved)
                })
            }
        }
        val version = beginEditor()
        val eligibleChoices = choices.toHashSet()
        activeEditor = showProxyChoiceSheet(context, title, labels, displayed.indexOf(saved),
            ProxyChoiceSheetOptions(
                explanation = context.getString(if (site != null) R.string.local_purpose_site_explanation
                    else R.string.local_purpose_target_explanation),
                searchHint = R.string.local_purpose_target_search,
                subtitles = subtitles,
                disabled = displayed.indices.filter { targets?.isSelectable(id, displayed[it]) != true ||
                    displayed[it] !in eligibleChoices }.toSet(),
                scrollToSelected = false,
                onDismiss = { finishEditor(version) },
            )) { index ->
                if (editorVersion != version) return@showProxyChoiceSheet
                finishEditor(version)
                displayed.getOrNull(index)?.takeIf { it in eligibleChoices }?.let(::confirm)
            }
    }
}
