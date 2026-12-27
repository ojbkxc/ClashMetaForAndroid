package com.github.kr328.clash.design

import android.content.Context
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import androidx.annotation.StringRes
import androidx.core.view.ViewCompat
import com.github.kr328.clash.design.preference.PreferenceScreen
import com.github.kr328.clash.design.preference.preferenceScreen
import com.github.kr328.clash.design.util.layoutInflater
import kotlinx.coroutines.CoroutineScope

/** A presentation-only container. Existing row bindings still own every value and listener. */
internal class SettingsGroups(private val page: PreferenceScreen) : PreferenceScreen by page {
    private lateinit var rows: LinearLayout
    override val root: ViewGroup get() = rows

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
    @StringRes guidance: Int,
    configure: SettingsGroups.() -> Unit,
): PreferenceScreen = preferenceScreen(context) {
    val intro = context.layoutInflater.inflate(R.layout.component_nested_settings_intro, root, false) as TextView
    intro.setText(guidance)
    root.addView(intro)
    SettingsGroups(this).configure()
}
