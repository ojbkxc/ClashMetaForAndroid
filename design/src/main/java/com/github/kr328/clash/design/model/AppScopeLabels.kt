package com.github.kr328.clash.design.model

import androidx.annotation.StringRes
import com.github.kr328.clash.design.R
import com.github.kr328.clash.service.model.AccessControlMode

/** The saved setting and the editable choice use the same localized names. */
object AppScopeLabels {
    @StringRes
    fun title(mode: AccessControlMode): Int = when (mode) {
        AccessControlMode.AcceptAll -> R.string.allow_all_apps
        AccessControlMode.AcceptSelected -> R.string.allow_selected_apps
        AccessControlMode.DenySelected -> R.string.deny_selected_apps
    }

    @StringRes
    fun hint(mode: AccessControlMode): Int = when (mode) {
        AccessControlMode.AcceptAll -> R.string.nested_apps_all
        AccessControlMode.AcceptSelected -> R.string.nested_apps_include
        AccessControlMode.DenySelected -> R.string.nested_apps_exclude
    }
}
