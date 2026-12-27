package com.github.kr328.clash

import android.content.ClipboardManager
import android.content.Context
import android.text.InputType
import android.widget.LinearLayout
import android.view.View
import com.google.android.material.button.MaterialButton
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.lifecycleScope
import com.github.kr328.clash.common.util.isHttpsSubscriptionLink
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.withProfile
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import com.google.android.material.textfield.TextInputEditText
import com.google.android.material.textfield.TextInputLayout
import kotlinx.coroutines.Dispatchers
import com.github.kr328.clash.service.SubscriptionFailure
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.net.URI
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.R as DesignR

object CustomSubscriptionDialog {
    // A queued second tap must not stack another dialog over the existing import.
    // Keys are weak to avoid retaining an Activity after recreation.
    private val openDialogs = java.util.WeakHashMap<AppCompatActivity, Unit>()

    private val INTERVAL_OPTIONS = listOf(
        DesignR.string.custom_subscription_interval_off to 0L,
        DesignR.string.custom_subscription_interval_6h to TimeUnit.HOURS.toMillis(6),
        DesignR.string.custom_subscription_interval_12h to TimeUnit.HOURS.toMillis(12),
        DesignR.string.custom_subscription_interval_24h to TimeUnit.HOURS.toMillis(24),
    )

    internal fun isValidSubscriptionUrl(url: String) = isHttpsSubscriptionLink(url)

    internal fun deriveHostFromUrl(url: String): String? {
        return try {
            URI(url.trim()).host?.removePrefix("www.")?.takeIf { it.isNotBlank() }
        } catch (_: Exception) {
            null
        }
    }

    fun show(
        activity: AppCompatActivity,
        onImported: (suspend (profileName: String) -> Unit)? = null,
        onDuplicateSwitched: (suspend (profileName: String) -> Unit)? = null,
        onError: (suspend (message: String) -> Unit)? = null,
    ) {
        if (activity.isFinishing || activity.isDestroyed || openDialogs.containsKey(activity)) return

        val density = activity.resources.displayMetrics.density
        val padH = (20 * density).toInt()
        val padTop = (12 * density).toInt()
        val gap = (10 * density).toInt()
        val urlInput = TextInputEditText(activity).apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            maxLines = 3
        }
        val urlLayout = TextInputLayout(
            activity,
            null,
            com.google.android.material.R.attr.textInputOutlinedStyle
        ).apply {
            val radius = 16f * density
            setBoxCornerRadii(radius, radius, radius, radius)
            boxBackgroundColor = activity.resolveThemedColor(DesignR.attr.colorSubtlePill)
            boxStrokeColor = activity.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
            hint = activity.getString(DesignR.string.profile_ui_import_hint)
            isErrorEnabled = true
            addView(urlInput)
        }

        val nameInput = TextInputEditText(activity).apply {
            inputType = InputType.TYPE_CLASS_TEXT
            maxLines = 1
        }
        val nameLayout = TextInputLayout(
            activity,
            null,
            com.google.android.material.R.attr.textInputOutlinedStyle
        ).apply {
            val radius = 16f * density
            setBoxCornerRadii(radius, radius, radius, radius)
            boxBackgroundColor = activity.resolveThemedColor(DesignR.attr.colorSubtlePill)
            boxStrokeColor = activity.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
            hint = activity.getString(DesignR.string.custom_subscription_name_hint)
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                topMargin = gap
            }
            addView(nameInput)
        }

        fun textButton() =
            activity.layoutInflater.inflate(DesignR.layout.profile_ui_text_button, null) as MaterialButton
        val paste = textButton().apply {
            setText(DesignR.string.custom_subscription_paste)
            setOnClickListener {
                val link = readClipboardUrl(activity)
                if (link == null) {
                    urlLayout.error = activity.getString(DesignR.string.profile_ui_clipboard_empty)
                } else {
                    urlLayout.error = null
                    urlInput.setText(link)
                    urlInput.setSelection(link.length)
                }
            }
        }
        var selectedIntervalIndex = INTERVAL_OPTIONS.lastIndex // Existing 24 hour default.
        val interval = textButton().apply {
            fun refresh() {
                text = activity.getString(DesignR.string.profile_ui_update_interval,
                    activity.getString(INTERVAL_OPTIONS[selectedIntervalIndex].first))
            }
            refresh()
            setOnClickListener {
                MaterialAlertDialogBuilder(activity)
                    .setTitle(DesignR.string.custom_subscription_interval_label)
                    .setSingleChoiceItems(INTERVAL_OPTIONS.map { activity.getString(it.first) }.toTypedArray(),
                        selectedIntervalIndex) { picker, index ->
                        selectedIntervalIndex = index
                        refresh()
                        picker.dismiss()
                    }
                    .setNegativeButton(DesignR.string.btn_cancel, null)
                    .show()
            }
        }
        val extra = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
            addView(nameLayout)
            addView(interval)
        }
        val more = textButton().apply {
            setText(DesignR.string.profile_ui_options)
            setOnClickListener {
                val open = extra.visibility == View.GONE
                extra.visibility = if (open) View.VISIBLE else View.GONE
                setText(if (open) DesignR.string.profile_ui_hide_options else DesignR.string.profile_ui_options)
            }
        }
        val importButton = activity.layoutInflater.inflate(DesignR.layout.profile_ui_import_button, null) as MaterialButton
        val alternate = textButton().apply { setText(DesignR.string.custom_subscription_more) }
        val cancel = textButton().apply { setText(DesignR.string.btn_cancel) }
        val container = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, padTop, padH, padTop)
            addView(urlLayout)
            addView(paste)
            addView(more)
            addView(extra)
            addView(importButton, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = gap })
            addView(alternate)
            addView(cancel)
        }

        val scroll = android.widget.ScrollView(activity).apply { addView(container) }
        val dialog = MaterialAlertDialogBuilder(activity)
            .setTitle(DesignR.string.custom_subscription_title)
            .setView(scroll)
            .create()

        alternate.setOnClickListener {
            dialog.dismiss()
            activity.startActivity(NewProfileActivity::class.intent)
        }
        cancel.setOnClickListener { dialog.dismiss() }

        // Keep the draft visible on recoverable failure, and block another submission
        // until the real import result arrives. No credentials are persisted by the UI.
        val controls = listOf<View>(urlInput, nameInput, paste, interval, more, importButton, alternate, cancel)
        fun setImporting(importing: Boolean) {
            dialog.setCancelable(!importing)
            dialog.setCanceledOnTouchOutside(!importing)
            controls.forEach { it.isEnabled = !importing }
            importButton.setText(if (importing) DesignR.string.custom_subscription_importing else DesignR.string.custom_subscription_import)
        }

        importButton.setOnClickListener {
            if (!importButton.isEnabled) return@setOnClickListener
            val rawUrl = urlInput.text?.toString()?.trim().orEmpty()
            if (!isValidSubscriptionUrl(rawUrl)) {
                urlInput.requestFocus()
                urlLayout.error = activity.getString(if (rawUrl.startsWith("http://", true))
                    com.github.kr328.clash.service.R.string.subscription_issue_https else DesignR.string.profile_ui_invalid_link)
                return@setOnClickListener
            }
            urlLayout.error = null
            val rawName = nameInput.text?.toString()?.trim().orEmpty()
            val finalName = rawName.ifBlank { deriveNameFromUrl(activity, rawUrl) }
            val intervalMs = INTERVAL_OPTIONS[selectedIntervalIndex].second
            setImporting(true)
            // Hide the keyboard so the disabled progress action remains visible.
            val keyboard = activity.getSystemService(Context.INPUT_METHOD_SERVICE)
                as? android.view.inputmethod.InputMethodManager
            keyboard?.hideSoftInputFromWindow(urlInput.windowToken, 0)

            importCustomSubscription(
                activity = activity,
                name = finalName,
                url = rawUrl,
                intervalMs = intervalMs,
                onImported = { name ->
                    dialog.dismiss()
                    onImported?.invoke(name)
                },
                onDuplicateSwitched = { name ->
                    dialog.dismiss()
                    (onDuplicateSwitched ?: onImported)?.invoke(name)
                },
                onError = { message ->
                    if (dialog.isShowing) {
                        setImporting(false)
                        urlLayout.error = message
                        scroll.post { scroll.smoothScrollTo(0, 0) }
                    } else {
                        onError?.invoke(message)
                    }
                },
            )
        }

        dialog.setOnDismissListener { openDialogs.remove(activity) }
        openDialogs[activity] = Unit
        try {
            dialog.show()
        } catch (failure: Exception) {
            openDialogs.remove(activity)
            throw failure
        }
    }

    private fun importCustomSubscription(
        activity: AppCompatActivity,
        name: String,
        url: String,
        intervalMs: Long,
        onImported: (suspend (profileName: String) -> Unit)?,
        onDuplicateSwitched: (suspend (profileName: String) -> Unit)?,
        onError: (suspend (message: String) -> Unit)?,
    ) {
        activity.lifecycleScope.launch {
            if (activity.isFinishing || activity.isDestroyed) return@launch

            // Pair<isDuplicate, profileName>
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    withProfile {
                        val existing = SubscriptionPolicy.matchProfile(
                            queryAll().filter { it.type == Profile.Type.Url }, "", url,
                            { it.uuid.toString() }, { it.source }, { it.pending }
                        )
                        check(existing?.pending != true) {
                            "subscription:draft"
                        }
                        val previousActive = queryActive()?.uuid
                        if (existing != null) {
                            // setActive silently ignores removed profiles. Report a switch
                            // only when the target still exists and our selection won.
                            check(setActiveIfCurrent(existing.uuid, previousActive)) { "subscription:changed" }
                            return@withProfile true to existing.name
                        }

                        val uuid = installUrl(null, "", name, url, intervalMs)
                        val created = checkNotNull(queryByUUID(uuid)?.takeIf { it.imported && it.source == url })
                        setActiveIfCurrent(uuid, previousActive)
                        false to created.name
                    }
                }
            }

            if (activity.isFinishing || activity.isDestroyed) return@launch

            if (result.isSuccess) {
                val (isDuplicate, resolvedName) = result.getOrThrow()
                if (isDuplicate) {
                    if (onDuplicateSwitched != null) {
                        onDuplicateSwitched.invoke(resolvedName)
                    } else {
                        onImported?.invoke(resolvedName)
                    }
                } else {
                    onImported?.invoke(resolvedName)
                }
            } else {
                val failure = result.exceptionOrNull()
                if (failure is CancellationException) throw failure
                val reason = activity.getString(SubscriptionFailure.from(failure).messageId)
                onError?.invoke(activity.getString(DesignR.string.custom_subscription_failed, reason))
            }
        }
    }

    private fun readClipboardUrl(context: Context): String? {
        return try {
            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            val text = clipboard?.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()?.trim()
            if (!text.isNullOrBlank() && isValidSubscriptionUrl(text)) {
                text
            } else {
                null
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun deriveNameFromUrl(context: Context, url: String): String {
        return deriveHostFromUrl(url) ?: context.getString(DesignR.string.custom_subscription_default_name)
    }
}
