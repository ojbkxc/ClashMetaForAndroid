package com.github.kr328.clash

/**
 * An automatic domain title is only a suggestion. A user who edits the field
 * owns it thereafter, even if they replace the URL or deliberately clear it.
 * A blank field still uses the existing domain default on import.
 */
internal class SubscriptionDraftTitle {
    private var manuallyEdited = false

    fun onUserEdit() { manuallyEdited = true }

    fun suggestedText(host: String?): String? =
        if (manuallyEdited) null else host.orEmpty()
}
