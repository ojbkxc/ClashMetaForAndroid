package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Typeface
import android.text.Editable
import android.text.TextWatcher
import android.view.inputmethod.EditorInfo
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.EditText
import android.widget.TextView
import androidx.appcompat.app.AlertDialog
import androidx.core.view.ViewCompat
import androidx.core.widget.NestedScrollView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.design.model.LocalPurposeSection
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlin.math.roundToInt

/** Configure only actual targets offered by the active profile API. Opening never mutates anything. */
internal class LocalPurposeRouteSheet(
    private val context: Context,
    private val refresh: () -> Unit,
    private val save: (LocalPurposeRoutes, LocalPurposeKind, String) -> Unit,
    private val restoreOnly: Boolean = false,
) {
    private val dialog = AppBottomSheetDialog(context)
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

    private val expanded = if (restoreOnly) LocalPurposeSection.values().toMutableSet()
        else mutableSetOf<LocalPurposeSection>()
    private val statusView = label("", 14f, primary).apply {
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val search = EditText(context).apply {
        hint = context.getString(R.string.local_purpose_search)
        inputType = android.text.InputType.TYPE_CLASS_TEXT
        imeOptions = EditorInfo.IME_ACTION_SEARCH
        setSingleLine(true)
        textSize = 14f
        setTextColor(primary)
        setHintTextColor(secondary)
        minimumHeight = dp(48)
        setPaddingRelative(dp(14), dp(8), dp(14), dp(8))
        setBackgroundResource(R.drawable.bg_proxy_soft_row)
        visibility = View.GONE
    }
    private val rows = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

    init {
        body.addView(label(context.getString(if (restoreOnly) R.string.local_purpose_recovery_title
            else R.string.local_purpose_title), 22f, primary, heading = true))
        body.addView(label(context.getString(if (restoreOnly) R.string.local_purpose_recovery_explanation
            else R.string.local_purpose_explanation), 14f, secondary))
        body.addView(statusView)
        body.addView(search, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT).apply { setMargins(dp(6), dp(6), dp(6), dp(6)) })
        body.addView(rows)
        search.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) { renderRows() }
        })
        search.setOnEditorActionListener { view, action, _ ->
            if (action != EditorInfo.IME_ACTION_SEARCH) false else {
                val keyboard = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? android.view.inputmethod.InputMethodManager
                keyboard?.hideSoftInputFromWindow(view.windowToken, 0)
                true
            }
        }
    }

    val isShowing: Boolean get() = dialog.isShowing

    private fun dp(value: Int) = (value * density).roundToInt()

    fun show() {
        render()
        dialog.setContentView(NestedScrollView(context).apply { addView(body) })
        dialog.show()
        body.requestFocus()
    }

    fun dismiss() = dialog.dismiss()

    fun update(snapshot: LocalPurposeRoutes) {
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
        current = null // never use a stale snapshot for a write after a readback error
        render()
    }

    private fun purposeLabelRes(purpose: LocalPurposeKind): Int = when (purpose) {
        LocalPurposeKind.Google -> R.string.route_google
        LocalPurposeKind.AI -> R.string.local_purpose_service_ai
        LocalPurposeKind.Streaming -> R.string.local_purpose_service_streaming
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

    private fun actionRow(title: String, detail: String?, enabled: Boolean, action: () -> Unit): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(52)
            setPaddingRelative(dp(10), dp(6), dp(10), dp(6))
            val ripple = android.util.TypedValue()
            if (context.theme.resolveAttribute(android.R.attr.selectableItemBackground, ripple, true))
                setBackgroundResource(ripple.resourceId)
            addView(label(title, 16f, primary).apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO })
            if (detail != null) addView(label(detail, 13f, secondary).apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO })
            contentDescription = listOfNotNull(title, detail).joinToString(", ")
            isFocusable = true
            setOnClickListener { action() }
            isEnabled = enabled
            alpha = if (enabled) 1f else .65f
        }
        rows.addView(row, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        return row
    }

    private fun render() {
        val snapshot = current
        val status = when {
            busy -> if (sending) R.string.local_purpose_saving else R.string.loading
            failed -> R.string.local_purpose_status_failed
            snapshot != null && restoreOnly && snapshot.status == LocalPurposeStatus.FollowSubscription &&
                snapshot.routes.values.none { it.isNotEmpty() } -> R.string.local_purpose_recovery_cleared
            snapshot != null -> statusLabel(snapshot.status)
            else -> R.string.local_purpose_status_unavailable
        }
        statusView.text = context.getString(status)
        statusView.setTextColor(if (failed) secondary else primary)
        search.visibility = if (snapshot != null && (!restoreOnly || snapshot.routes.values.any { it.isNotEmpty() }))
            View.VISIBLE else View.GONE
        search.isEnabled = !busy
        renderRows()
    }

    private fun renderRows() {
        // Keep the edit field itself attached while searching; only rebuild service rows.
        rows.removeAllViews()
        val snapshot = current
        val query = search.text?.toString().orEmpty().trim()
        var matched = false
        if (snapshot != null) for (section in LocalPurposeSection.values()) {
            val all = LocalPurposeKind.values().filter {
                it.section == section && (!restoreOnly || snapshot.group(it).isNotEmpty())
            }
            val matching = all.filter { it.matches(query, purposeLabel(it)) }
            if (matching.isEmpty()) continue
            matched = true
            val searchActive = query.isNotEmpty()
            val open = searchActive || section in expanded
            val configured = all.count { snapshot.group(it).isNotEmpty() }
            val count = context.getString(R.string.local_purpose_section_count, configured, all.size)
            val marker = if (open) "▾" else "▸"
            actionRow("$marker ${sectionLabel(section)}", count, !searchActive) {
                if (section in expanded) expanded.remove(section) else expanded.add(section)
                renderRows()
            }.apply {
                ViewCompat.setAccessibilityHeading(this, true)
                contentDescription = "${sectionLabel(section)}, $count"
                ViewCompat.setStateDescription(this, context.getString(if (open)
                    R.string.local_purpose_section_expanded else R.string.local_purpose_section_collapsed))
            }
            if (open) for (purpose in matching) {
                val group = snapshot.group(purpose)
                val detail = when {
                    group.isEmpty() -> context.getString(R.string.local_purpose_follow)
                    group !in snapshot.selectableGroups -> context.getString(R.string.local_purpose_target_invalid, group)
                    else -> context.getString(R.string.local_purpose_configured, group)
                }
                actionRow(purposeLabel(purpose), detail, !busy && canChoose(snapshot, purpose)) {
                    choose(snapshot, purpose)
                }
            }
        }
        if (snapshot != null && !matched && (!restoreOnly || snapshot.routes.values.any { it.isNotEmpty() }))
            rows.addView(label(context.getString(R.string.local_purpose_search_empty), 14f, secondary))
        actionRow(context.getString(R.string.local_purpose_refresh), null, !busy) {
            busy = true
            current = null
            render()
            refresh()
        }
    }

    private fun canChoose(snapshot: LocalPurposeRoutes, purpose: LocalPurposeKind): Boolean =
        if (restoreOnly) snapshot.canChange(purpose, "") else snapshot.canChoose(purpose)

    private fun choose(snapshot: LocalPurposeRoutes, purpose: LocalPurposeKind) {
        if (!isShowing || busy || current !== snapshot || !canChoose(snapshot, purpose)) return
        val choices = listOf("") + if (!restoreOnly && snapshot.canEdit) snapshot.selectableGroups.filterNot {
            it != snapshot.group(purpose) &&
                com.github.kr328.clash.design.model.RouteNodePresentation.isSubscriptionHint(it, false)
        } else emptyList()
        fun confirm(group: String) {
            if (!isShowing || busy || current !== snapshot || (restoreOnly && group.isNotEmpty()) ||
                !snapshot.canChange(purpose, group)) return
            val target = group.ifEmpty { context.getString(R.string.local_purpose_follow) }
            AlertDialog.Builder(context)
                .setTitle(R.string.local_purpose_confirm_title)
                .setMessage(context.getString(R.string.local_purpose_confirm, purposeLabel(purpose), target))
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok) { _, _ ->
                    if (!isShowing || busy || current !== snapshot || (restoreOnly && group.isNotEmpty()) ||
                        !snapshot.canChange(purpose, group))
                        return@setPositiveButton
                    busy = true
                    sending = true
                    render()
                    save(snapshot, purpose, group)
                }.show()
        }
        // When restoring there is only one possible action; keep the explicit confirmation
        // but don't make people choose the same action a second time.
        if (choices.size == 1) {
            confirm("")
            return
        }
        val labels = choices.map { it.ifEmpty { context.getString(R.string.local_purpose_follow) } }
        showProxyChoiceSheet(context, purposeLabelRes(purpose), labels, choices.indexOf(snapshot.group(purpose))) { index ->
            choices.getOrNull(index)?.let(::confirm)
        }
    }
}
