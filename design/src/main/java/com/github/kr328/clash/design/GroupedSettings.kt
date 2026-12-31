package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import androidx.annotation.StringRes
import androidx.core.view.ViewCompat
import com.github.kr328.clash.design.preference.PreferenceScreen
import com.github.kr328.clash.design.preference.preferenceScreen
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.view.SettingsRow
import kotlinx.coroutines.CoroutineScope
import kotlin.math.roundToInt

/** A presentation-only container. Existing row bindings still own every value and listener. */
internal class SettingsGroups(private val page: PreferenceScreen) : PreferenceScreen by page {
    // Introductory tips may be shown before the first grouped row.
    private var rows: LinearLayout? = null
    override val root: ViewGroup get() = rows ?: page.root

    /** Hide rarely used controls without changing the bound values or their lifecycle. */
    fun advanced(@StringRes title: Int? = null, configure: SettingsGroups.() -> Unit) {
        val disclosure = context.layoutInflater.inflate(
            R.layout.component_nested_settings_advanced, page.root, false,
        )
        page.root.addView(disclosure)
        val content = disclosure.findViewById<LinearLayout>(R.id.nested_advanced_content)
        val toggle = disclosure.findViewById<SettingsRow>(R.id.nested_advanced_toggle)
        val nestedPage = object : PreferenceScreen by page {
            override val root: ViewGroup get() = content
        }
        SettingsGroups(nestedPage).configure()
        fun render(expanded: Boolean, animate: Boolean = false) {
            content.visibility = if (expanded) View.VISIBLE else View.GONE
            toggle.title = context.getText(
                title ?: if (expanded) R.string.settings_simple_collapse else R.string.settings_simple_expand
            )
            toggle.setDisclosure(expanded, animate)
        }
        render(false)
        toggle.setOnClickListener { render(content.visibility != View.VISIBLE, animate = true) }
    }

    /** Plain, non-interactive information shares the same text and page gutter as settings. */
    fun value(text: CharSequence) {
        val density = context.resources.displayMetrics.density
        val padX = (16 * density).roundToInt()
        val padY = (14 * density).roundToInt()
        val insideCard = rows != null
        root.addView(TextView(context).apply {
            this.text = text
            textSize = 17f
            typeface = android.graphics.Typeface.create("sans-serif-medium", android.graphics.Typeface.NORMAL)
            setTextColor(context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface))
            if (!insideCard) {
                background = androidx.appcompat.content.res.AppCompatResources.getDrawable(context, R.drawable.bg_settings_card)
            }
            setPaddingRelative(padX, padY, padX, padY)
            setTextIsSelectable(true)
        }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            if (!insideCard) {
                val gutter = (16 * density).roundToInt()
                marginStart = gutter
                marginEnd = gutter
            }
        })
    }

    fun section(@StringRes label: Int) {
        val group = context.layoutInflater.inflate(R.layout.component_nested_settings_group, page.root, false)
        group.findViewById<TextView>(R.id.nested_section_title).apply {
            setText(label)
            ViewCompat.setAccessibilityHeading(this, true)
        }
        rows = group.findViewById(R.id.nested_section_rows)
        page.root.addView(group)
    }
}

internal fun CoroutineScope.groupedSettingsPage(
    context: Context,
    @StringRes guidance: Int? = null,
    configure: SettingsGroups.() -> Unit,
): PreferenceScreen = preferenceScreen(context) {
    if (guidance != null) {
        val intro = context.layoutInflater.inflate(R.layout.component_nested_settings_intro, root, false) as TextView
        intro.setText(guidance)
        root.addView(intro)
    }
    SettingsGroups(this).configure()
    root.limitReadableWidth()
}
