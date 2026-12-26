package com.github.kr328.clash

import android.content.ClipboardManager
import android.content.Context
import android.text.InputType
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.withProfile
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import com.google.android.material.textfield.TextInputEditText
import com.google.android.material.textfield.TextInputLayout
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.net.URI
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.R as DesignR

object CustomSubscriptionDialog {
    private val INTERVAL_OPTIONS = listOf(
        DesignR.string.custom_subscription_interval_off to 0L,
        DesignR.string.custom_subscription_interval_6h to TimeUnit.HOURS.toMillis(6),
        DesignR.string.custom_subscription_interval_12h to TimeUnit.HOURS.toMillis(12),
        DesignR.string.custom_subscription_interval_24h to TimeUnit.HOURS.toMillis(24),
    )

    internal fun isValidSubscriptionUrl(url: String): Boolean {
        val trimmed = url.trim()
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return false
        return (uri.scheme.equals("http", true) || uri.scheme.equals("https", true)) &&
            !uri.host.isNullOrBlank() && (uri.port == -1 || uri.port in 1..65535)
    }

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
        if (activity.isFinishing || activity.isDestroyed) return

        val density = activity.resources.displayMetrics.density
        val padH = (20 * density).toInt()
        val padTop = (12 * density).toInt()
        val gap = (10 * density).toInt()
        val chipPadH = (12 * density).toInt()
        val chipHeight = (44 * density).toInt()
        val chipGap = (8 * density).toInt()

        val clipboardUrl = readClipboardUrl(activity)

        val urlInput = TextInputEditText(activity).apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            maxLines = 3
            if (!clipboardUrl.isNullOrBlank()) {
                setText(clipboardUrl)
                setSelection(clipboardUrl.length)
            }
        }
        val urlLayout = TextInputLayout(
            activity,
            null,
            com.google.android.material.R.attr.textInputOutlinedStyle
        ).apply {
            val radius = 16f * density
            setBoxCornerRadii(radius, radius, radius, radius)
            hint = activity.getString(DesignR.string.custom_subscription_url_hint)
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
            hint = activity.getString(DesignR.string.custom_subscription_name_hint)
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                topMargin = gap
            }
            addView(nameInput)
        }

        val selectedTextColor = activity.resolveThemedColor(DesignR.attr.colorPrimaryButtonText)
        val unselectedTextColor = activity.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
        val secondaryTextColor = activity.resolveThemedColor(DesignR.attr.colorTextSecondary)

        val intervalLabel = TextView(activity).apply {
            text = activity.getString(DesignR.string.custom_subscription_interval_label)
            textSize = 13f
            setTextColor(secondaryTextColor)
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                topMargin = (14 * density).toInt()
                bottomMargin = (6 * density).toInt()
            }
        }

        var selectedIntervalIndex = INTERVAL_OPTIONS.lastIndex // Default: 24h
        val chipViews = mutableListOf<TextView>()

        fun updateChipSelection() {
            chipViews.forEachIndexed { idx, chip ->
                val isSelected = idx == selectedIntervalIndex
                chip.isSelected = isSelected
                chip.background = ContextCompat.getDrawable(
                    activity,
                    if (isSelected) DesignR.drawable.bg_chip_selected else DesignR.drawable.bg_chip_unselected
                )
                chip.setTextColor(if (isSelected) selectedTextColor else unselectedTextColor)
            }
        }

        val intervalRow = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            )
            INTERVAL_OPTIONS.forEachIndexed { index, (labelRes, _) ->
                val chip = TextView(activity).apply {
                    text = activity.getString(labelRes)
                    textSize = 12.5f
                    gravity = Gravity.CENTER
                    minHeight = chipHeight
                    setPadding(chipPadH, chipGap, chipPadH, chipGap)
                    isClickable = true
                    isFocusable = true
                    layoutParams = LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.WRAP_CONTENT,
                        LinearLayout.LayoutParams.WRAP_CONTENT
                    ).apply {
                        if (index > 0) marginStart = chipGap
                    }
                    setOnClickListener {
                        selectedIntervalIndex = index
                        updateChipSelection()
                    }
                }
                chipViews.add(chip)
                addView(chip)
            }
        }
        updateChipSelection()

        val container = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, padTop, padH, 0)
            addView(urlLayout)
            addView(nameLayout)
            addView(intervalLabel)
            addView(android.widget.HorizontalScrollView(activity).apply {
                isHorizontalScrollBarEnabled = false
                addView(intervalRow)
                post { scrollTo(intervalRow.width, 0) }
            })
        }

        val dialog = MaterialAlertDialogBuilder(activity)
            .setTitle(DesignR.string.custom_subscription_title)
            .setView(android.widget.ScrollView(activity).apply { addView(container) })
            .setPositiveButton(DesignR.string.custom_subscription_import, null)
            .setNegativeButton(DesignR.string.btn_cancel, null)
            .setNeutralButton(DesignR.string.custom_subscription_more) { _, _ ->
                activity.startActivity(NewProfileActivity::class.intent)
            }
            .create()

        dialog.setOnShowListener {
            dialog.getButton(android.app.AlertDialog.BUTTON_POSITIVE).setOnClickListener {
                val rawUrl = urlInput.text?.toString()?.trim().orEmpty()
                if (!isValidSubscriptionUrl(rawUrl)) {
                    urlInput.requestFocus()
                    urlLayout.error = activity.getString(DesignR.string.custom_subscription_invalid_url)
                    return@setOnClickListener
                }
                urlLayout.error = null
                val rawName = nameInput.text?.toString()?.trim().orEmpty()
                val finalName = rawName.ifBlank { deriveNameFromUrl(activity, rawUrl) }
                val intervalMs = INTERVAL_OPTIONS[selectedIntervalIndex].second
                dialog.dismiss()

                importCustomSubscription(
                    activity = activity,
                    name = finalName,
                    url = rawUrl,
                    intervalMs = intervalMs,
                    onImported = onImported,
                    onDuplicateSwitched = onDuplicateSwitched,
                    onError = onError,
                )
            }
        }

        dialog.show()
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
            val progressDialog = withContext(Dispatchers.Main) {
                if (activity.isFinishing || activity.isDestroyed) return@withContext null
                MaterialAlertDialogBuilder(activity)
                    .setTitle(DesignR.string.custom_subscription_title)
                    .setMessage(DesignR.string.custom_subscription_importing)
                    .setCancelable(false)
                    .show()
            }

            // Pair<isDuplicate, profileName>
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    withProfile {
                        val existing = SubscriptionPolicy.matchProfile(
                            queryAll().filter { it.type == Profile.Type.Url }, "", url,
                            { it.uuid.toString() }, { it.source }, { it.pending }
                        )
                        check(existing?.pending != true) {
                            activity.getString(DesignR.string.profile_review_draft)
                        }
                        if (existing != null) {
                            setActive(existing)
                            return@withProfile true to existing.name
                        }

                        val uuid = create(Profile.Type.Url, name, url)
                        try {
                            patch(uuid, name, url, intervalMs)
                            withContext(NonCancellable) {
                                commit(uuid)
                            }
                        } catch (e: Exception) {
                            // Only release the draft. A completed import can outlive its activity.
                            withContext(NonCancellable) {
                                runCatching {
                                    val draft = queryByUUID(uuid)
                                    if (draft != null && !draft.imported && draft.pending &&
                                        draft.name == name && draft.source == url && draft.interval == intervalMs
                                    ) release(uuid)
                                }
                            }
                            throw e
                        }
                        val created = checkNotNull(queryByUUID(uuid)?.takeIf {
                            it.imported && !it.pending && it.source == url
                        })
                        setActive(created)
                        false to created.name
                    }
                }
            }

            withContext(Dispatchers.Main) {
                if (progressDialog?.isShowing == true) {
                    progressDialog.dismiss()
                }
            }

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
                val reason = result.exceptionOrNull()?.message
                    ?: activity.getString(DesignR.string.unknown_error)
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
