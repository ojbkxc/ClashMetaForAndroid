package com.github.kr328.clash

import com.github.kr328.clash.service.model.AccessControlMode

/** Batch edits apply only to the visible package filter; hidden selections are not deletions. */
internal object AccessControlSelection {
    enum class Edit { All, None, Invert }

    fun edit(selected: MutableSet<String>, visible: Set<String>, action: Edit) {
        when (action) {
            Edit.All -> selected.addAll(visible)
            Edit.None -> selected.removeAll(visible)
            Edit.Invert -> visible.forEach { if (!selected.remove(it)) selected.add(it) }
        }
    }

    /** Non-text clipboard items and unrelated text must never erase an existing policy. */
    fun importText(selected: MutableSet<String>, visible: Set<String>, text: CharSequence?): Boolean {
        if (text.isNullOrBlank()) return false
        val matched = text.toString().lineSequence().map { it.trim() }.filter { it in visible }.toSet()
        if (matched.isEmpty()) return false
        selected.removeAll(visible)
        selected.addAll(matched)
        return true
    }

    fun needsReconnect(previousMode: AccessControlMode, nextMode: AccessControlMode,
                       previous: Set<String>, next: Set<String>): Boolean =
        previousMode != nextMode || nextMode != AccessControlMode.AcceptAll && previous != next

    fun merge(initial: Set<String>, edited: Set<String>, latest: Set<String>): Set<String> =
        (latest - (initial - edited)) + (edited - initial)
}
