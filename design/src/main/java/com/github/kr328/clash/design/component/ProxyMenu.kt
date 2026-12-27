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
import com.github.kr328.clash.design.ProxyDesign
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.model.RouteGrid
import com.github.kr328.clash.design.model.RouteRegionPreset
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlinx.coroutines.channels.Channel
import kotlin.math.roundToInt

/** Rebuild each time from the same UiStore as the inline region chips; no stale menu checks. */
class ProxyMenu(
    private val context: Context,
    private val uiStore: UiStore,
    private val requests: Channel<ProxyDesign.Request>,
    private val changeColumns: (Int) -> Unit,
    private val actualColumns: () -> Int,
    private val checkRouteHealth: () -> Unit,
    private val canTest: () -> Boolean,
    private val locateCurrent: () -> Unit,
    private val selectedNode: () -> String?,
    private val testCoverage: () -> String?,
    private val restoreDefaultMode: () -> Unit,
    private val canRestoreDefaultMode: () -> Boolean,
    private val canConfigurePurposes: () -> Boolean,
    private val configurePurposes: () -> Unit,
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
        fun row(parent: LinearLayout, icon: Int, title: Int, summary: String? = null, dismiss: Boolean = true, action: () -> Unit): LinearLayout {
            val fg = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
            val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
            val r = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPaddingRelative(dp(8), dp(8), dp(6), dp(8))
                minimumHeight = dp(52)
                val ripple = TypedValue()
                if (context.theme.resolveAttribute(android.R.attr.selectableItemBackground, ripple, true))
                    setBackgroundResource(ripple.resourceId)
                isFocusable = true
                contentDescription = listOfNotNull(context.getString(title), summary).joinToString(", ")
                setOnClickListener { if (dismiss) dialog.dismiss(); action() }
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
            return r
        }
        fun choice(parent: LinearLayout, icon: Int, title: Int, options: List<Int>, index: Int, apply: (Int) -> Unit) {
            row(parent, icon, title, options.getOrNull(index)?.let(context::getString)) {
                showProxyChoiceSheet(context, title, options.map(context::getString), index) { i ->
                    if (i != index) apply(i)
                }
            }
        }
        heading(R.string.proxy_more_title, main = true)
        val list = body
        selectedNode()?.takeIf { it.isNotBlank() }?.let { selected ->
            row(list, R.drawable.ic_baseline_search, R.string.route_locate_current, selected, action = locateCurrent)
        }
        val preferred = RouteGrid.preferred(uiStore.proxyLine)
        val next = if (preferred == 2) 3 else 2
        row(list, R.drawable.ic_baseline_view_list, R.string.route_columns_title,
            context.getString(R.string.proxy_more_columns_value, actualColumns())) { changeColumns(next) }
        val sorts = listOf(ProxySort.Default, ProxySort.Title, ProxySort.Delay)
        choice(list, R.drawable.ic_baseline_swap_vert, R.string.sort, listOf(R.string.default_, R.string.name, R.string.route_sort_node_latency),
            sorts.indexOf(uiStore.proxySort)) { uiStore.proxySort = sorts[it]; requests.trySend(ProxyDesign.Request.ReloadAll) }
        val advanced = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
        }
        lateinit var disclosure: LinearLayout
        fun updateDisclosure() {
            val expanded = advanced.visibility == View.VISIBLE
            disclosure.getChildAt(disclosure.childCount - 1).rotation = if (expanded) 270f else 90f
            ViewCompat.setStateDescription(disclosure, context.getString(
                if (expanded) R.string.proxy_more_open else R.string.proxy_more_closed))
        }
        disclosure = row(body, R.drawable.ic_baseline_view_list, R.string.proxy_more_advanced, dismiss = false) {
            advanced.visibility = if (advanced.visibility == View.VISIBLE) View.GONE else View.VISIBLE
            updateDisclosure()
        }
        updateDisclosure()
        body.addView(advanced)
        if (canConfigurePurposes()) row(advanced, R.drawable.ic_home_settings_line, R.string.local_purpose_entry, action = configurePurposes)
        row(advanced, R.drawable.ic_outline_info, R.string.proxy_more_delay) {
            val detail = listOfNotNull(context.getString(R.string.route_latency_help_body), testCoverage()).joinToString("\n\n")
            AlertDialog.Builder(context).setTitle(R.string.proxy_more_delay)
                .setMessage(detail).setPositiveButton(android.R.string.ok, null).show()
        }
        if (canRestoreDefaultMode()) row(advanced, R.drawable.ic_baseline_sync, R.string.route_follow_profile) {
            AlertDialog.Builder(context).setTitle(R.string.route_follow_profile)
                .setMessage(R.string.route_restore_default_note)
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok) { _, _ -> restoreDefaultMode() }.show()
        }
        choice(advanced, R.drawable.ic_baseline_hide, R.string.proxy_more_manual_only, listOf(R.string.disabled, R.string.enabled),
            if (uiStore.proxyExcludeNotSelectable) 1 else 0) {
            uiStore.proxyExcludeNotSelectable = it == 1
            requests.trySend(ProxyDesign.Request.ReLaunch)
        }
        if (canTest()) row(advanced, R.drawable.ic_baseline_sync, R.string.proxy_more_check) {
            AlertDialog.Builder(context).setTitle(R.string.proxy_more_check)
                .setMessage(R.string.route_url_health_confirm).setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok) { _, _ -> checkRouteHealth() }.show()
        }
        dialog.setContentView(scroll)
        dialog.show()
    }

    private fun dp(n: Int) = (context.resources.displayMetrics.density * n).roundToInt()

    data class RegionPreset(
        val labelResId: Int,
        val pattern: String,
    )

    companion object {
        val REGION_PRESETS = listOf(
            RegionPreset(R.string.route_region_all, RouteRegionPreset.All.pattern),
            RegionPreset(R.string.region_hk, RouteRegionPreset.HongKong.pattern),
            RegionPreset(R.string.region_jp, RouteRegionPreset.Japan.pattern),
            RegionPreset(R.string.region_sg, RouteRegionPreset.Singapore.pattern),
            RegionPreset(R.string.region_us, RouteRegionPreset.UnitedStates.pattern),
            RegionPreset(R.string.region_tw, RouteRegionPreset.Taiwan.pattern),
            RegionPreset(R.string.region_kr, RouteRegionPreset.SouthKorea.pattern),
        )
    }
}
