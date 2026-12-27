package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Typeface
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.ImageView
import android.widget.LinearLayout
import androidx.core.widget.NestedScrollView
import android.widget.TextView
import androidx.appcompat.app.AlertDialog
import androidx.core.view.ViewCompat
import com.github.kr328.clash.core.model.ProxySort
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.design.ProxyDesign
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlinx.coroutines.channels.Channel
import kotlin.math.roundToInt

/** Rebuild each time from the same UiStore as the inline region chips; no stale menu checks. */
class ProxyMenu(
    private val context: Context,
    private var mode: TunnelState.Mode?,
    private val uiStore: UiStore,
    private val requests: Channel<ProxyDesign.Request>,
    private val updateConfig: () -> Unit,
    private val testNodes: () -> Unit,
    private val checkRouteHealth: () -> Unit,
    private val canTest: () -> Boolean,
    private val onRegionFilterChanged: () -> Unit,
) {
    fun show() {
        val dialog = AppBottomSheetDialog(context)
        val scroll = NestedScrollView(context).apply { isFillViewport = false }
        val body = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPaddingRelative(dp(16), dp(4), dp(16), dp(12))
        }
        scroll.addView(body)
        fun heading(title: Int, main: Boolean = false) {
            body.addView(TextView(context).apply {
                setText(title)
                textSize = if (main) 22f else 14f
                setTextColor(context.resolveThemedColor(if (main) com.google.android.material.R.attr.colorOnSurface else R.attr.colorTextSecondary))
                setTypeface(typeface, Typeface.BOLD)
                setPaddingRelative(dp(4), dp(if (main) 2 else 14), dp(4), dp(6))
                ViewCompat.setAccessibilityHeading(this, true)
            })
        }
        fun group(title: Int): LinearLayout {
            heading(title)
            return LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setBackgroundResource(R.drawable.bg_b)
                clipToOutline = true
                body.addView(this)
            }
        }
        fun row(parent: LinearLayout, icon: Int, title: Int, summary: String? = null, enabled: Boolean = true, action: () -> Unit) {
            val fg = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
            val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
            val r = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPaddingRelative(dp(14), dp(8), dp(14), dp(8))
                minimumHeight = dp(52)
                val ripple = TypedValue()
                if (context.theme.resolveAttribute(android.R.attr.selectableItemBackground, ripple, true))
                    setBackgroundResource(ripple.resourceId)
                isFocusable = true
                contentDescription = listOfNotNull(context.getString(title), summary).joinToString(", ")
                setOnClickListener { dialog.dismiss(); action() }
                isEnabled = enabled
                if (!enabled) alpha = 0.5f
            }
            fun image(res: Int, size: Int, tint: Int) {
                r.addView(ImageView(context).apply {
                    setImageResource(res)
                    setColorFilter(tint)
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                }, LinearLayout.LayoutParams(dp(size), dp(size)))
            }
            image(icon, 21, fg)
            val labels = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPaddingRelative(dp(14), 0, dp(4), 0)
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                addView(TextView(context).apply { setText(title); textSize = 16f; setTextColor(fg) })
                if (summary != null) addView(TextView(context).apply {
                    text = summary; textSize = 13f; setTextColor(secondary)
                })
            }
            r.addView(labels, LinearLayout.LayoutParams(0, -2, 1f))
            image(R.drawable.ic_proxy_disclosure, 16, secondary)
            parent.addView(r)
        }
        fun choice(parent: LinearLayout, icon: Int, title: Int, options: List<Int>, index: Int, apply: (Int) -> Unit) {
            row(parent, icon, title, options.getOrNull(index)?.let(context::getString)) {
                AlertDialog.Builder(context).setTitle(title)
                    .setSingleChoiceItems(options.map { context.getString(it) }.toTypedArray(), index) { picker, i ->
                        picker.dismiss()
                        if (i != index) apply(i)
                    }
                    .setNegativeButton(android.R.string.cancel, null).show()
            }
        }
        heading(R.string.proxy_more_title, main = true)
        val nodes = group(R.string.proxy_more_nodes)
        row(nodes, R.drawable.ic_outline_flash, R.string.route_test_node_latency,
            context.getString(R.string.proxy_more_direct_note), canTest(), testNodes)
        row(nodes, R.drawable.ic_outline_info, R.string.route_latency_help_title) {
            AlertDialog.Builder(context).setTitle(R.string.route_latency_help_title)
                .setMessage(R.string.route_latency_help_body).setPositiveButton(android.R.string.ok, null).show()
        }
        val list = group(R.string.proxy_more_list)
        choice(list, R.drawable.ic_outline_label, R.string.region_filter, REGION_PRESETS.map { it.labelResId },
            REGION_PRESETS.indexOfFirst { it.pattern == uiStore.proxyRegionFilter }) {
            uiStore.proxyRegionFilter = REGION_PRESETS[it].pattern
            onRegionFilterChanged()
        }
        choice(list, R.drawable.ic_baseline_view_list, R.string.layout, listOf(R.string.single, R.string.doubles, R.string.multiple),
            uiStore.proxyLine - 1) { uiStore.proxyLine = it + 1; updateConfig() }
        val advanced = group(R.string.proxy_more_advanced)
        val sorts = listOf(ProxySort.Default, ProxySort.Title, ProxySort.Delay)
        choice(advanced, R.drawable.ic_baseline_swap_vert, R.string.sort, listOf(R.string.default_, R.string.name, R.string.route_sort_node_latency),
            sorts.indexOf(uiStore.proxySort)) { uiStore.proxySort = sorts[it]; requests.trySend(ProxyDesign.Request.ReloadAll) }
        choice(advanced, R.drawable.ic_baseline_hide, R.string.route_hide_auto_groups, listOf(R.string.disabled, R.string.enabled),
            if (uiStore.proxyExcludeNotSelectable) 1 else 0) {
            uiStore.proxyExcludeNotSelectable = it == 1
            requests.trySend(ProxyDesign.Request.ReLaunch)
        }
        val modes = listOf(null, TunnelState.Mode.Direct, TunnelState.Mode.Global, TunnelState.Mode.Rule)
        choice(advanced, R.drawable.ic_baseline_dns, R.string.mode, listOf(R.string.dont_modify, R.string.direct_mode, R.string.global_mode, R.string.rule_mode),
            modes.indexOf(mode)) { requests.trySend(ProxyDesign.Request.PatchMode(modes[it])) }
        row(advanced, R.drawable.ic_baseline_sync, R.string.route_url_health_label,
            context.getString(R.string.proxy_more_health_note), canTest()) {
            AlertDialog.Builder(context).setTitle(R.string.route_url_health_label)
                .setMessage(R.string.route_url_health_confirm).setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok) { _, _ -> checkRouteHealth() }.show()
        }
        dialog.setContentView(scroll)
        dialog.show()
    }

    fun setConfirmedMode(value: TunnelState.Mode?) { mode = value }
    private fun dp(n: Int) = (context.resources.displayMetrics.density * n).roundToInt()

    data class RegionPreset(
        val labelResId: Int,
        val pattern: String,
    )

    companion object {
        val REGION_PRESETS = listOf(
            RegionPreset(R.string.region_all, ""),
            RegionPreset(R.string.region_hk, "HK|Hong Kong|香港"),
            RegionPreset(R.string.region_jp, "JP|Japan|日本|东京|大阪|Tokyo|Osaka"),
            RegionPreset(R.string.region_sg, "SG|Singapore|新加坡|狮城"),
            RegionPreset(R.string.region_us, "US|USA|United States|America|美国|洛杉矶|硅谷|西雅图|纽约|圣何塞"),
            RegionPreset(R.string.region_tw, "TW|Taiwan|台湾|台北|Taipei"),
            RegionPreset(R.string.region_kr, "KR|Korea|韩国|首尔|Seoul"),
        )
    }
}
