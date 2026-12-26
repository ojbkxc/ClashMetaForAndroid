package com.github.kr328.clash

import android.content.ClipboardManager
import android.content.Context
import android.text.InputType
import android.widget.LinearLayout
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.lifecycleScope
import com.github.kr328.clash.common.util.intent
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
    private val DEFAULT_UPDATE_INTERVAL_MS = TimeUnit.HOURS.toMillis(24)

    fun show(
        activity: AppCompatActivity,
        onImported: (suspend (profileName: String) -> Unit)? = null,
        onError: (suspend (message: String) -> Unit)? = null,
    ) {
        if (activity.isFinishing || activity.isDestroyed) return

        val density = activity.resources.displayMetrics.density
        val padH = (20 * density).toInt()
        val padTop = (12 * density).toInt()
        val gap = (10 * density).toInt()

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
            hint = activity.getString(DesignR.string.custom_subscription_name_hint)
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                topMargin = gap
            }
            addView(nameInput)
        }

        val container = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, padTop, padH, 0)
            addView(urlLayout)
            addView(nameLayout)
        }

        val dialog = MaterialAlertDialogBuilder(activity)
            .setTitle(DesignR.string.custom_subscription_title)
            .setView(container)
            .setPositiveButton(DesignR.string.custom_subscription_import, null)
            .setNegativeButton(DesignR.string.btn_cancel, null)
            .setNeutralButton(DesignR.string.custom_subscription_more) { _, _ ->
                activity.startActivity(NewProfileActivity::class.intent)
            }
            .create()

        dialog.setOnShowListener {
            dialog.getButton(android.app.AlertDialog.BUTTON_POSITIVE).setOnClickListener {
                val rawUrl = urlInput.text?.toString()?.trim().orEmpty()
                if (!rawUrl.startsWith("http://", ignoreCase = true) &&
                    !rawUrl.startsWith("https://", ignoreCase = true)
                ) {
                    urlLayout.error = activity.getString(DesignR.string.custom_subscription_invalid_url)
                    return@setOnClickListener
                }
                urlLayout.error = null
                val rawName = nameInput.text?.toString()?.trim().orEmpty()
                val finalName = rawName.ifBlank { deriveNameFromUrl(activity, rawUrl) }
                dialog.dismiss()

                importCustomSubscription(activity, finalName, rawUrl, onImported, onError)
            }
        }

        dialog.show()
    }

    private fun importCustomSubscription(
        activity: AppCompatActivity,
        name: String,
        url: String,
        onImported: (suspend (profileName: String) -> Unit)?,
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

            val result = withContext(Dispatchers.IO) {
                runCatching {
                    withProfile {
                        val uuid = create(Profile.Type.Url, name, url)
                        try {
                            patch(uuid, name, url, DEFAULT_UPDATE_INTERVAL_MS)
                            withContext(NonCancellable) {
                                commit(uuid)
                            }
                            val created = queryByUUID(uuid)
                            if (created != null) {
                                setActive(created)
                            }
                            created?.name ?: name
                        } catch (e: Exception) {
                            runCatching { delete(uuid) }
                            throw e
                        }
                    }
                }
            }

            withContext(Dispatchers.Main) {
                if (progressDialog?.isShowing == true) {
                    progressDialog.dismiss()
                }
            }

            if (result.isSuccess) {
                onImported?.invoke(result.getOrDefault(name))
            } else {
                val reason = result.exceptionOrNull()?.message ?: "Unknown error"
                onError?.invoke(activity.getString(DesignR.string.custom_subscription_failed, reason))
            }
        }
    }

    private fun readClipboardUrl(context: Context): String? {
        return try {
            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            val text = clipboard?.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()?.trim()
            if (!text.isNullOrBlank() &&
                (text.startsWith("http://", ignoreCase = true) || text.startsWith("https://", ignoreCase = true))
            ) {
                text
            } else {
                null
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun deriveNameFromUrl(context: Context, url: String): String {
        return try {
            val host = URI(url).host?.removePrefix("www.")
            if (!host.isNullOrBlank()) host else context.getString(DesignR.string.custom_subscription_default_name)
        } catch (_: Exception) {
            context.getString(DesignR.string.custom_subscription_default_name)
        }
    }
}
