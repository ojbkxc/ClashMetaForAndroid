package com.github.kr328.clash.design.component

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
import androidx.core.view.ViewCompat
import androidx.core.widget.NestedScrollView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.model.CustomWebsiteRoute
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeBrowse
import com.github.kr328.clash.design.model.LocalPurposeFilter
import com.github.kr328.clash.design.model.LocalPurposeRouteState
import com.github.kr328.clash.design.model.RouteNodePresentation
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.design.model.LocalPurposeSection
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.limitReadableWidth
import kotlin.math.roundToInt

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
    private val body = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        isFocusableInTouchMode = true
        setPaddingRelative(dp(16), dp(4), dp(16), dp(16))
    }

    private var filter = LocalPurposeFilter.Common
    private var catalogOpen = false
    private val displayRows = mutableListOf<DisplayRow>()
    private val customItemIds = linkedMapOf<String, Long>()
    private var nextCustomItemId = 1000L
    private val labels by lazy { LocalPurposeKind.values().associateWith { purposeLabel(it) } }
    private val selectedBg = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val selectedFg = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val idleBg = context.resolveThemedColor(R.attr.colorSubtlePill)
    private val chipViews = linkedMapOf<LocalPurposeFilter, TextView>()
    private val scopeFilters = LocalPurposeFilter.values().filter { it.isScope && it != LocalPurposeFilter.Configured }
    private val categoryFilters = LocalPurposeFilter.values().filterNot { it.isScope }

    private sealed class DisplayRow {
        data class Heading(val section: LocalPurposeSection?) : DisplayRow()
        data class Service(val snapshot: LocalPurposeRoutes, val id: String, val purpose: LocalPurposeKind?,
            val title: String, val detail: String, val spokenDetail: String, val enabled: Boolean) : DisplayRow()
    }

    private val statusView = label("", 14f, primary).apply {
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val search = EditText(context).apply {
        hint = context.getString(R.string.local_purpose_search_all)
        inputType = android.text.InputType.TYPE_CLASS_TEXT
        imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        if (android.os.Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
        setSingleLine(true)
        textSize = 14f
        setTextColor(primary)
        setHintTextColor(secondary)
        minimumHeight = dp(48)
        setPaddingRelative(dp(14), dp(8), dp(14), dp(8))
        setBackgroundResource(R.drawable.bg_proxy_soft_row)
        visibility = View.GONE
    }
    private val filters = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        visibility = View.GONE
        // Scope and category are distinct rows. A category searches the full catalog,
        // while selecting a scope clears that category, preserving the original filters.
        addView(filterRow(scopeFilters))
        addView(filterRow(categoryFilters))
    }

    private fun filterRow(kinds: List<LocalPurposeFilter>) = HorizontalScrollView(context).apply {
        isHorizontalScrollBarEnabled = false
        overScrollMode = View.OVER_SCROLL_NEVER
        isFillViewport = false
        isHorizontalFadingEdgeEnabled = true
        setFadingEdgeLength(dp(12))
        addView(LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            setPaddingRelative(0, 0, 0, 0)
            for (kind in kinds) {
                val chip = TextView(context).apply {
                    text = context.getString(filterLabel(kind))
                    textSize = 13f
                    gravity = Gravity.CENTER
                    minimumHeight = dp(48)
                    minimumWidth = dp(48)
                    setSingleLine(true)
                    isFocusable = true
                    setOnClickListener {
                        if (busy) return@setOnClickListener
                        filter = kind
                        if (search.text?.isNotEmpty() == true) search.setText("")
                        else renderRows(resetPosition = true)
                    }
                }
                chipViews[kind] = chip
                addView(chip, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginEnd = dp(4) })
            }
        })
    }
    private val titleView = label("", 20f, primary, heading = true)
    private val explanationView = label("", 13f, secondary)
    private val addButton = actionButton(R.string.local_purpose_add) {
        if (!busy && !failed && current?.hasRevision == true) {
            catalogOpen = !catalogOpen
            filter = LocalPurposeFilter.Common
            search.setText("")
            render()
        }
    }
    private val customButton = actionButton(R.string.local_purpose_add_website, primaryAction = false) { showWebsiteForm() }
    private val resetButton = actionButton(R.string.local_purpose_reset_all, primaryAction = false) { confirmResetAll() }

    private val secondaryActions = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        addView(customButton, LinearLayout.LayoutParams(0, -2, 1f))
        addView(resetButton, LinearLayout.LayoutParams(0, -2, 1f))
    }

    private fun actionButton(textRes: Int, primaryAction: Boolean = true, action: () -> Unit) = TextView(context).apply {
        setText(textRes)
        textSize = 14f
        setTextColor(if (primaryAction) selectedFg else primary)
        gravity = Gravity.CENTER
        minimumHeight = dp(48)
        isFocusable = true
        setTypeface(Typeface.DEFAULT, Typeface.BOLD)
        background = chipBackground(primaryAction, !primaryAction)
        setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
        setOnClickListener { action() }
    }

    private val emptyView = label("", 14f, secondary).apply { visibility = View.GONE }
    private val refreshButton = ImageButton(context).apply {
        minimumHeight = dp(48)
        minimumWidth = dp(48)
        setImageResource(R.drawable.ic_baseline_sync)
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
        private val icon = android.widget.FrameLayout(context).apply {
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        private var iconBound = false
        private var boundIconPurpose: LocalPurposeKind? = null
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
            setPaddingRelative(dp(8), dp(8), dp(8), dp(8))
            addView(icon, LayoutParams(dp(36), dp(36)).apply { marginEnd = dp(12) })
            addView(LinearLayout(context).apply {
                orientation = VERTICAL
                addView(title, LayoutParams(-1, -2))
                addView(detail, LayoutParams(-1, -2))
            }, LayoutParams(0, -2, 1f))
            addView(chevron, LayoutParams(dp(18), dp(18)).apply { marginStart = dp(8) })
        }
        fun bind(row: DisplayRow.Service) {
            if (!iconBound || boundIconPurpose != row.purpose) {
                icon.removeAllViews()
                icon.addView(purposeServiceIcon(context, row.purpose, 36))
                boundIconPurpose = row.purpose
                iconBound = true
            }
            title.text = row.title
            detail.text = row.detail
            chevron.visibility = if (row.enabled) View.VISIBLE else View.INVISIBLE
            contentDescription = "${row.title}, ${row.spokenDetail}"
            alpha = if (row.enabled) 1f else .7f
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
                setPaddingRelative(dp(12), dp(10), dp(12), dp(6))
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
        val controls = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        if (!fullPage) controls.addView(LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(titleView,
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(refreshButton, LinearLayout.LayoutParams(dp(48), dp(48)))
        })
        controls.addView(explanationView)
        controls.addView(addButton)
        controls.addView(secondaryActions)
        statusView.setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
        statusView.setBackgroundResource(R.drawable.bg_proxy_soft_row)
        controls.addView(statusView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(4); bottomMargin = dp(6) })
        controls.addView(search, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT).apply { setMargins(0, dp(4), 0, dp(4)) })
        controls.addView(filters)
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
            override fun afterTextChanged(s: Editable?) { renderRows(resetPosition = true) }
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

    fun dismiss() { dialog?.dismiss() }

    fun update(snapshot: LocalPurposeRoutes) {
        if (current == null && !restoreOnly && snapshot.hasRevision && !hasConfigured(snapshot))
            catalogOpen = true
        busy = false
        sending = false
        failed = false
        current = snapshot
        render()
    }

    fun showFailure() {
        busy = false
        sending = false
        failed = true
        // Preserve last-known rows as read-only; never allow stale writes.
        current = current?.copy(status = LocalPurposeStatus.Failed, failure = null)
        render()
    }

    private fun purposeLabelRes(purpose: LocalPurposeKind): Int = when (purpose) {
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

    private fun purposeLabel(purpose: LocalPurposeKind) = context.getString(purposeLabelRes(purpose))

    private fun sectionLabel(section: LocalPurposeSection): String = context.getString(when (section) {
        LocalPurposeSection.Domestic -> R.string.local_purpose_section_domestic
        LocalPurposeSection.Overseas -> R.string.local_purpose_section_overseas
    })

    private fun statusLabel(status: LocalPurposeStatus): Int = when (status) {
        LocalPurposeStatus.Unavailable -> R.string.local_purpose_status_unavailable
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
        explanationView.setText(if (restoreOnly) R.string.local_purpose_recovery_explanation else R.string.local_purpose_explanation)
        addButton.setText(if (catalogOpen) R.string.local_purpose_back_configured else R.string.local_purpose_add)
        addButton.visibility = if (!restoreOnly && snapshot?.hasRevision == true) View.VISIBLE else View.GONE
        addButton.isEnabled = !busy && !failed
        addButton.alpha = if (addButton.isEnabled) 1f else .55f
        customButton.visibility = if (!restoreOnly && catalogOpen && snapshot?.hasRevision == true) View.VISIBLE else View.GONE
        resetButton.visibility = if (!restoreOnly && snapshot != null && hasConfigured(snapshot)) View.VISIBLE else View.GONE
        resetButton.isEnabled = !busy && !failed && snapshot?.canResetAll == true
        resetButton.alpha = if (resetButton.isEnabled) 1f else .55f
        secondaryActions.visibility = if (customButton.visibility == View.VISIBLE || resetButton.visibility == View.VISIBLE)
            View.VISIBLE else View.GONE
        customButton.isEnabled = !busy && !failed && snapshot?.canEdit == true && snapshot.customRoutes.size < CustomWebsiteRoute.MAX_ROUTES
        customButton.setText(if ((snapshot?.customRoutes?.size ?: 0) >= CustomWebsiteRoute.MAX_ROUTES) R.string.local_purpose_website_limit else R.string.local_purpose_add_website)
        customButton.alpha = if (customButton.isEnabled) 1f else .55f
        statusView.visibility = if (!restoreOnly && !busy && !failed && snapshot?.status == LocalPurposeStatus.FollowSubscription && !hasConfigured(snapshot)) View.GONE else View.VISIBLE
        search.visibility = if (snapshot != null && (catalogOpen || hasConfigured(snapshot))) View.VISIBLE else View.GONE
        search.setHint(if (catalogOpen) R.string.local_purpose_search_all else R.string.local_purpose_search)
        search.isEnabled = !busy
        filters.visibility = if (catalogOpen && !restoreOnly && snapshot != null) View.VISIBLE else View.GONE
        renderRows()
    }

    private fun renderRows(resetPosition: Boolean = false) {
        val snapshot = current
        val query = search.text?.toString().orEmpty().trim()
        val selectedChips = filter.selectedChips(query)
        for ((kind, chip) in chipViews) {
            val selected = kind in selectedChips
            chip.isSelected = selected
            chip.isEnabled = !busy
            chip.background = chipBackground(selected, kind.isScope)
            chip.setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
            chip.setTextColor(if (selected) selectedFg else primary)
            chip.paint.isFakeBoldText = selected || kind.isScope
            ViewCompat.setStateDescription(chip, context.getString(
                if (selected) R.string.local_purpose_choice_selected else R.string.not_selected
            ))
        }

        displayRows.clear()
        if (snapshot != null) {
            val matching = LocalPurposeBrowse.visible(snapshot, if (catalogOpen) filter else LocalPurposeFilter.Configured, query, !catalogOpen || restoreOnly) { labels.getValue(it) }
            for ((section, purposes) in matching.groupBy { it.section }) {
                displayRows.add(DisplayRow.Heading(section))
                for (purpose in purposes) {
                    val group = snapshot.effectiveLocalGroup(purpose)
                    val inherited = snapshot.group(purpose).isEmpty() && group.isNotEmpty()
                    val state = LocalPurposeBrowse.state(snapshot, purpose)
                    val detail = if (failed || snapshot.status in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict,
                        LocalPurposeStatus.Unavailable)) {
                        if (group.isEmpty()) context.getString(R.string.local_purpose_unverified_empty)
                        else routeDetail(LocalPurposeRouteState.Unverified, group)
                    } else routeDetail(state, group)
                    // Keep the truthful receipt wording visible, not just spoken to TalkBack.
                    // Loaded means a supplementary rule was loaded, not that a site is reachable.
                    val shown = if (inherited) context.getString(R.string.local_purpose_inherit_from,
                        purposeLabel(requireNotNull(purpose.defaultPurpose)), detail) else detail
                    val spoken = shown
                    displayRows.add(DisplayRow.Service(snapshot, purpose.wireName, purpose, labels.getValue(purpose),
                        shown, spoken, !busy && !failed && canChoose(snapshot, purpose.wireName)))
                }
            }
            if (!catalogOpen || query.isNotBlank() || filter == LocalPurposeFilter.All) {
                val websites = LocalPurposeBrowse.visibleCustom(snapshot, if (catalogOpen) filter else LocalPurposeFilter.Configured, query, restoreOnly)
                if (websites.isNotEmpty()) displayRows.add(DisplayRow.Heading(null))
                websites.forEach { id ->
                    val host = CustomWebsiteRoute.host(id) ?: return@forEach
                    val group = snapshot.group(id)
                    if (group.isNotEmpty()) {
                        val detail = routeDetail(LocalPurposeBrowse.state(snapshot, id), group)
                        displayRows.add(DisplayRow.Service(snapshot, id, null, host, detail, detail,
                            !busy && !failed && canChoose(snapshot, id)))
                    }
                }
            }
        }
        catalogAdapter.notifyDataSetChanged()
        if (resetPosition && displayRows.isNotEmpty()) list.setSelection(0)
        list.visibility = if (displayRows.isEmpty()) View.GONE else View.VISIBLE
        val showEmpty = snapshot?.hasRevision == true && displayRows.isEmpty() && !busy && !failed &&
            snapshot.status !in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict, LocalPurposeStatus.Unavailable)
        emptyView.visibility = if (showEmpty) View.VISIBLE else View.GONE
        emptyView.text = context.getString(if (query.isEmpty() && !catalogOpen)
            R.string.local_purpose_configured_empty else R.string.local_purpose_search_empty)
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

    private fun targetChoices(snapshot: LocalPurposeRoutes, id: String): List<String> {
        val saved = snapshot.group(id)
        return (listOf("").filter { snapshot.canChange(id, it) } +
            if (!restoreOnly && snapshot.canEdit) snapshot.selectableGroups.filter { name ->
                (name == saved || !RouteNodePresentation.isSubscriptionHint(name, false)) &&
                    (snapshot.canChange(id, name) || name == saved)
            } else emptyList()).distinct()
    }

    private fun canChoose(snapshot: LocalPurposeRoutes, id: String): Boolean =
        snapshot.canChange(id, "") || (!restoreOnly && snapshot.canEdit &&
            snapshot.selectableGroups.any { name ->
                (name == snapshot.group(id) || !RouteNodePresentation.isSubscriptionHint(name, false)) &&
                    snapshot.canChange(id, name)
            })

    private fun showWebsiteForm() {
        val snapshot = current ?: return
        if (!catalogOpen || busy || failed || !snapshot.canEdit || snapshot.customRoutes.size >= CustomWebsiteRoute.MAX_ROUTES) return
        val input = EditText(context).apply {
            hint = context.getString(R.string.local_purpose_website_hint)
            inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_URI or
                android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            if (android.os.Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            setSingleLine(true)
            minimumHeight = dp(48)
        }
        val form = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPaddingRelative(dp(24), dp(8), dp(24), dp(12))
            addView(label(context.getString(R.string.local_purpose_website_explanation), 13f, secondary))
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
                val id = CustomWebsiteRoute.normalizeId(input.text?.toString().orEmpty())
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
        prompt.window?.addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE)
        prompt.window?.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        prompt.show()
    }

    private fun confirmResetAll() {
        val before = current ?: return
        if (!isShowing || restoreOnly || busy || failed || !before.canResetAll) return
        MaterialAlertDialogBuilder(context)
            .setTitle(R.string.local_purpose_reset_all)
            .setMessage(R.string.local_purpose_reset_all_confirm)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.local_purpose_reset_all) { _, _ ->
                submit(before, LocalPurposeRoutes.RESET_ALL, "")
            }.show()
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
        render()
        save(latest, id, group)
    }

    private fun choose(snapshot: LocalPurposeRoutes, id: String, purpose: LocalPurposeKind?) {
        if (!isShowing || busy || failed || current?.sameRevision(snapshot) != true || !canChoose(snapshot, id)) return
        val title = purpose?.let(::purposeLabel) ?: CustomWebsiteRoute.host(id) ?: return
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
            MaterialAlertDialogBuilder(context)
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
                }.show()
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
        showProxyChoiceSheet(context, title, labels, displayed.indexOf(saved),
            ProxyChoiceSheetOptions(
                explanation = context.getString(R.string.local_purpose_target_explanation),
                searchHint = R.string.local_purpose_target_search,
                subtitles = subtitles,
                disabled = displayed.indices.filter { !snapshot.canChange(id, displayed[it]) || displayed[it] !in choices }.toSet(),
                scrollToSelected = false,
            )) { index ->
                displayed.getOrNull(index)?.takeIf { it in choices }?.let(::confirm)
            }
    }
}
