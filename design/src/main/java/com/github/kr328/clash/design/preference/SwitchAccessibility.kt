package com.github.kr328.clash.design.preference

import android.view.View
import android.widget.Switch
import androidx.core.view.AccessibilityDelegateCompat
import androidx.core.view.ViewCompat
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import com.github.kr328.clash.design.databinding.PreferenceSwitchBinding

/** Exposes the actual displayed switch state through the row that owns the click.
 * Root switches continue to report only their accepted state, never a speculative toggle.
 */
internal fun PreferenceSwitchBinding.bindSwitchAccessibility() {
    ViewCompat.setAccessibilityDelegate(root, object : AccessibilityDelegateCompat() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfoCompat) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            info.className = Switch::class.java.name
            info.isCheckable = true
            info.isChecked = switchView.isChecked
            info.text = listOf(titleView.text, summaryView.text)
                .filterNot { it.isNullOrBlank() }.joinToString("\n")
        }
    })
}
