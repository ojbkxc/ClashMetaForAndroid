package com.github.kr328.clash.design.component

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.RippleDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.RadioGroup
import androidx.core.widget.NestedScrollView
import android.widget.TextView
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import androidx.appcompat.widget.AppCompatRadioButton
import androidx.core.view.ViewCompat
import com.github.kr328.clash.core.model.ProxySort
import com.github.kr328.clash.design.ProxyDesign
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.model.RouteGrid
import com.github.kr328.clash.design.model.RouteRegionPreset
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.model.SettingsRowGeometry
import com.google.android.material.switchmaterial.SwitchMaterial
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
    private val subscriptionHints: () -> List<String> = { emptyList() },
) {
    fun show() {
        val dialog = AppBottomSheetDialog(context)
        val scroll = NestedScrollView(context).apply { isFillViewport = false }
        val body = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPaddingRelative(dp(16), dp(4), dp(16), dp(12))
        }
        scroll.addView(body)
        body.limitReadableWidth()
        val fg = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
        val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
        val config = context.resources.configuration

        fun heading(title: Int) {
            body.addView(TextView(context).apply {
                setText(title)
                textSize = 20f
                setTextColor(fg)
                setTypeface(typeface, Typeface.BOLD)
                setPaddingRelative(dp(4), dp(2), dp(4), dp(6))
                ViewCompat.setAccessibilityHeading(this, true)
            })
        }
        fun image(res: Int, size: Int, tint: Int): ImageView = ImageView(context).apply {
            setImageResource(res)
            setColorFilter(tint)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            layoutParams = LinearLayout.LayoutParams(dp(size), dp(size))
        }

        fun rowFrame(icon: Int, title: Int, labelAccessible: Boolean = false): LinearLayout =
            LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPaddingRelative(dp(8), dp(6), dp(6), dp(6))
                minimumHeight = dp(48)
                addView(image(icon, 20, fg))
                addView(TextView(context).apply {
                    setText(title)
                    textSize = 16f
                    setTextColor(fg)
                    setPaddingRelative(dp(12), 0, dp(8), 0)
                    if (!labelAccessible) importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                }, LinearLayout.LayoutParams(0, -2, 1f))
            }

        fun applyRipple(view: View) {
            val ripple = TypedValue()
            if (context.theme.resolveAttribute(android.R.attr.selectableItemBackground, ripple, true))
                view.setBackgroundResource(ripple.resourceId)
        }

        // Trailing value shares the title row; the full value remains available to TalkBack.
        fun row(parent: LinearLayout, icon: Int, title: Int, summary: String? = null, dismiss: Boolean = true, action: () -> Unit): LinearLayout {
            val r = rowFrame(icon, title).apply {
                applyRipple(this)
                isFocusable = true
                contentDescription = listOfNotNull(context.getString(title), summary).joinToString(", ")
                setOnClickListener { if (dismiss) dialog.dismiss(); action() }
                if (summary != null) {
                    val label = getChildAt(1) as TextView
                    val trailing = TextView(context).apply {
                        text = summary
                        textSize = 13f
                        setTextColor(secondary)
                        gravity = Gravity.END
                        setPaddingRelative(0, 0, dp(8), 0)
                        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                    }
                    val density = context.resources.displayMetrics.density
                    val neededDp = (label.paint.measureText(label.text.toString()) +
                        trailing.paint.measureText(summary) + label.paddingLeft + label.paddingRight) / density
                    if (SettingsRowGeometry.stackAccessory(config.screenWidthDp, config.fontScale, neededDp)) {
                        // Give long node names/translated values their own width, rather than
                        // clipping either title or accessory in a 320dp or large-font window.
                        removeView(label)
                        val labels = LinearLayout(context).apply {
                            orientation = LinearLayout.VERTICAL
                            addView(label, LinearLayout.LayoutParams(-1, -2))
                            trailing.gravity = Gravity.START
                            trailing.setPaddingRelative(dp(12), dp(2), dp(8), 0)
                            addView(trailing, LinearLayout.LayoutParams(-1, -2))
                        }
                        addView(labels, LinearLayout.LayoutParams(0, -2, 1f))
                    } else {
                        trailing.maxWidth = dp((config.screenWidthDp.coerceAtMost(600) * .38f)
                            .roundToInt().coerceIn(64, 220))
                        addView(trailing, LinearLayout.LayoutParams(-2, -2))
                    }
                }
                addView(image(R.drawable.ic_proxy_disclosure, 16, secondary))
            }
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

        // Both explicit choices replace the previous blind toggle. Preference is retained
        // when the actual grid has to adapt to a narrower display or larger system font.
        fun columnChoices(parent: LinearLayout) {
            val row = rowFrame(R.drawable.ic_baseline_view_list, R.string.route_columns_title, labelAccessible = true)
            val controls = RadioGroup(context).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
            val buttons = listOf(2, 3).associateWith { count ->
                AppCompatRadioButton(context).apply {
                    id = View.generateViewId()
                    text = context.getString(R.string.proxy_more_columns_value, count)
                    contentDescription = context.getString(R.string.route_columns_title) + ", " + text
                    textSize = 13f
                    buttonDrawable = null
                    gravity = Gravity.CENTER
                    minimumWidth = dp(48)
                    minimumHeight = dp(48)
                    layoutParams = RadioGroup.LayoutParams(-2, -2).apply { marginStart = dp(4) }
                    controls.addView(this)
                }
            }
            val adaptedHint = TextView(context).apply {
                setTextColor(secondary)
                textSize = 13f
                setPaddingRelative(dp(43), 0, dp(4), dp(6))
                visibility = View.GONE
                accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            }
            fun renderChoices() {
                buttons.forEach { (_, button) ->
                    val selected = button.isChecked
                    val shape = GradientDrawable().apply {
                        cornerRadius = dp(16).toFloat()
                        setColor(context.resolveThemedColor(if (selected) R.attr.colorPrimaryButtonBg else R.attr.colorSubtlePill))
                    }
                    val mask = GradientDrawable().apply { cornerRadius = dp(16).toFloat(); setColor(-1) }
                    val ripple = RippleDrawable(ColorStateList.valueOf(
                        (context.resolveThemedColor(if (selected) R.attr.colorPrimaryButtonText else com.google.android.material.R.attr.colorOnSurface) and 0x00ffffff) or 0x24000000
                    ), shape, mask)
                    button.background = InsetDrawable(ripple, 0, dp(8), 0, dp(8))
                    button.setPaddingRelative(dp(12), dp(11), dp(12), dp(11))
                    button.setTextColor(if (selected) context.resolveThemedColor(R.attr.colorPrimaryButtonText) else fg)
                    button.setTypeface(Typeface.DEFAULT, if (selected) Typeface.BOLD else Typeface.NORMAL)
                }
                val shown = actualColumns()
                adaptedHint.text = context.getString(R.string.proxy_more_columns_adapted, shown)
                adaptedHint.visibility = if (shown != RouteGrid.preferred(uiStore.proxyLine)) View.VISIBLE else View.GONE
            }
            controls.check(buttons.getValue(RouteGrid.preferred(uiStore.proxyLine)).id)
            renderChoices()
            // Keep one row when the *localized* title and controls fit at the current font size;
            // otherwise put the choices on their own row rather than squeezing the title.
            val label = row.getChildAt(1) as TextView
            val labelWidth = label.paint.measureText(label.text.toString()) + label.paddingLeft + label.paddingRight
            val controlWidth = buttons.values.sumOf { button ->
                val natural = button.paint.measureText(button.text.toString()).roundToInt() +
                    button.paddingLeft + button.paddingRight
                maxOf(button.minimumWidth, natural) + dp(4)
            }
            val constrained = labelWidth + controlWidth + dp(32 + 14 + 21 + 8) > dp(config.screenWidthDp)
            if (constrained) {
                parent.addView(row)
                controls.setPaddingRelative(dp(39), 0, dp(6), 0)
                buttons.values.forEach { button ->
                    button.layoutParams = RadioGroup.LayoutParams(0, -2, 1f).apply { marginStart = dp(4) }
                }
                parent.addView(controls, LinearLayout.LayoutParams(-1, -2))
            } else {
                row.addView(controls, LinearLayout.LayoutParams(-2, -2))
                parent.addView(row)
            }
            parent.addView(adaptedHint)
            controls.setOnCheckedChangeListener { _, checkedId ->
                val chosen = buttons.entries.firstOrNull { it.value.id == checkedId }?.key ?: return@setOnCheckedChangeListener
                if (chosen != RouteGrid.preferred(uiStore.proxyLine)) changeColumns(chosen)
                renderChoices()
            }
        }

        fun manualOnlySwitch(parent: LinearLayout) {
            val switch = SwitchMaterial(context).apply {
                isChecked = uiStore.proxyExcludeNotSelectable
                contentDescription = context.getString(R.string.proxy_more_manual_only)
                minimumWidth = dp(48)
                minimumHeight = dp(48)
            }
            val r = rowFrame(R.drawable.ic_baseline_hide, R.string.proxy_more_manual_only).apply {
                // A single native checkable accessibility target, not duplicate row/switch announcements.
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                applyRipple(this)
                setOnClickListener { switch.isChecked = !switch.isChecked }
                addView(switch, LinearLayout.LayoutParams(-2, -2))
            }
            switch.setOnCheckedChangeListener { _, checked ->
                if (uiStore.proxyExcludeNotSelectable == checked) return@setOnCheckedChangeListener
                uiStore.proxyExcludeNotSelectable = checked
                dialog.dismiss()
                requests.trySend(ProxyDesign.Request.ReLaunch)
            }
            parent.addView(r)
        }

        heading(R.string.proxy_more_title)
        val list = body
        selectedNode()?.takeIf { it.isNotBlank() }?.let { selected ->
            row(list, R.drawable.ic_baseline_search, R.string.proxy_more_locate_selection, selected, action = locateCurrent)
        }
        if (subscriptionHints().isNotEmpty()) {
            row(list, R.drawable.ic_outline_info, R.string.proxy_more_subscription_info) {
                val hints = subscriptionHints()
                if (hints.isNotEmpty()) showSubscriptionInfo(hints)
            }
        }
        columnChoices(list)
        val sorts = listOf(ProxySort.Default, ProxySort.Title, ProxySort.Delay)
        choice(list, R.drawable.ic_baseline_swap_vert, R.string.sort, listOf(R.string.default_, R.string.name, R.string.route_sort_node_latency),
            sorts.indexOf(uiStore.proxySort)) { uiStore.proxySort = sorts[it]; requests.trySend(ProxyDesign.Request.ReloadAll) }
        // Frequently used, user-configured routing belongs at the first menu level.
        if (canConfigurePurposes()) row(list, R.drawable.ic_home_settings_line, R.string.local_purpose_entry, action = configurePurposes)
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
        disclosure = row(body, R.drawable.ic_settings_adjust_line, R.string.proxy_more_advanced, dismiss = false) {
            advanced.visibility = if (advanced.visibility == View.VISIBLE) View.GONE else View.VISIBLE
            updateDisclosure()
        }
        updateDisclosure()
        body.addView(advanced)
        row(advanced, R.drawable.ic_outline_info, R.string.proxy_more_delay) {
            val detail = listOfNotNull(context.getString(R.string.route_latency_help_body), testCoverage()).joinToString("\n\n")
            MaterialAlertDialogBuilder(context).setTitle(R.string.proxy_more_delay)
                .setMessage(detail).setPositiveButton(android.R.string.ok, null).show()
        }
        if (canRestoreDefaultMode()) row(advanced, R.drawable.ic_baseline_sync, R.string.route_follow_profile) {
            MaterialAlertDialogBuilder(context).setTitle(R.string.route_follow_profile)
                .setMessage(R.string.route_restore_default_note)
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok) { _, _ -> restoreDefaultMode() }.show()
        }
        manualOnlySwitch(advanced)
        if (canTest()) row(advanced, R.drawable.ic_baseline_sync, R.string.proxy_more_check) {
            MaterialAlertDialogBuilder(context).setTitle(R.string.proxy_more_check)
                .setMessage(R.string.route_url_health_confirm).setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok) { _, _ -> checkRouteHealth() }.show()
        }
        dialog.setContentView(scroll)
        dialog.show()
    }

    private fun showSubscriptionInfo(labels: List<String>) {
        val dialog = AppBottomSheetDialog(context)
        val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
        val text = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPaddingRelative(dp(16), dp(4), dp(16), dp(16))
            addView(TextView(context).apply {
                setText(R.string.proxy_more_subscription_info)
                textSize = 20f
                setTypeface(typeface, Typeface.BOLD)
                setTextColor(primary)
                setPaddingRelative(dp(4), dp(6), dp(4), dp(10))
                ViewCompat.setAccessibilityHeading(this, true)
            })
            for (label in labels) addView(TextView(context).apply {
                this.text = label
                setTextColor(primary)
                textSize = 14f
                setPaddingRelative(dp(12), dp(10), dp(12), dp(10))
                minimumHeight = dp(48)
                gravity = Gravity.CENTER_VERTICAL
            }, LinearLayout.LayoutParams(-1, -2))
        }
        dialog.setContentView(NestedScrollView(context).apply { addView(text) })
        text.limitReadableWidth()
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
