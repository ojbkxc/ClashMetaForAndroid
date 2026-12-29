package com.github.kr328.clash

import android.content.ClipboardManager
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.os.Build
import androidx.core.view.WindowInsetsCompat
import android.view.Gravity
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.widget.ImageButton
import android.widget.FrameLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.widget.addTextChangedListener
import androidx.core.widget.NestedScrollView
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import android.text.InputType
import android.widget.LinearLayout
import android.view.View
import com.google.android.material.button.MaterialButton
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.lifecycleScope
import com.github.kr328.clash.common.util.isHttpsSubscriptionLink
import com.github.kr328.clash.common.util.normalizePastedSubscriptionLink
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.withProfile
import com.github.kr328.clash.v2board.PanelEndpoints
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
        val source = normalizePastedSubscriptionLink(url) ?: return null
        return PanelEndpoints.subscriptionPanelHost(source)
            ?: runCatching { URI(source).host?.removePrefix("www.")?.takeIf { it.isNotBlank() } }.getOrNull()
    }

    fun show(
        activity: AppCompatActivity,
        onImported: (suspend (profileName: String) -> Unit)? = null,
        onDuplicateSwitched: (suspend (profileName: String) -> Unit)? = null,
        onError: (suspend (message: String) -> Unit)? = null,
        initialUrl: String? = null,
        onFileImportRequested: (() -> Unit)? = null,
        onPhotoQrRequested: (() -> Unit)? = null,
    ) {
        if (activity.isFinishing || activity.isDestroyed || openDialogs.containsKey(activity)) return

        val density = activity.resources.displayMetrics.density
        val padH = (20 * density).toInt()
        val padTop = (12 * density).toInt()
        val gap = (8 * density).toInt()
        fun dp(value: Int) = (value * density).toInt()
        val primary = activity.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
        val secondary = activity.resolveThemedColor(DesignR.attr.colorTextSecondary)
        val outline = activity.resolveThemedColor(DesignR.attr.colorFieldOutline)
        val urlInput = TextInputEditText(activity).apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI or
                InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            setHorizontallyScrolling(false)
            minLines = 1
            maxLines = 3
            minHeight = dp(54)
            textSize = 15f
            gravity = Gravity.CENTER_VERTICAL
            setPaddingRelative(dp(14), dp(12), dp(10), dp(12))
            isSaveEnabled = false
            if (Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            background = null
        }
        val urlLayout = TextInputLayout(
            activity,
            null,
            com.google.android.material.R.attr.textInputOutlinedStyle
        ).apply {
            boxBackgroundMode = TextInputLayout.BOX_BACKGROUND_OUTLINE
            val radius = 18f * density
            setBoxCornerRadii(radius, radius, radius, radius)
            boxBackgroundColor = activity.resolveThemedColor(DesignR.attr.colorSubtlePill)
            boxStrokeColor = primary
            setBoxStrokeColorStateList(ColorStateList(
                arrayOf(intArrayOf(android.R.attr.state_focused), intArrayOf()),
                intArrayOf(primary, outline)))
            boxStrokeWidth = dp(1)
            boxStrokeWidthFocused = dp(1)
            hint = activity.getString(DesignR.string.profile_ui_import_label)
            addView(urlInput)
            endIconMode = TextInputLayout.END_ICON_CUSTOM
            // Material 1.6.1's end icon provides a native 48dp minimum touch target.
            setEndIconDrawable(DesignR.drawable.ic_subscription_paste)
            setEndIconContentDescription(DesignR.string.custom_subscription_paste)
            setEndIconTintList(ColorStateList.valueOf(secondary))
            setEndIconOnClickListener {
                val link = readClipboardUrl(activity)
                if (link == null) {
                    error = activity.getString(DesignR.string.profile_ui_clipboard_empty)
                } else {
                    error = null
                    urlInput.setText(link)
                    urlInput.setSelection(link.length)
                }
            }
        }

        urlInput.addTextChangedListener { urlLayout.error = null }
        val nameInput = TextInputEditText(activity).apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            setSingleLine(true)
            textSize = 15f
            minHeight = dp(54)
            setPaddingRelative(dp(14), dp(12), dp(14), dp(12))
            isSaveEnabled = false
            if (Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            background = null
        }
        val nameLayout = TextInputLayout(
            activity,
            null,
            com.google.android.material.R.attr.textInputOutlinedStyle
        ).apply {
            boxBackgroundMode = TextInputLayout.BOX_BACKGROUND_OUTLINE
            val radius = 18f * density
            setBoxCornerRadii(radius, radius, radius, radius)
            boxBackgroundColor = activity.resolveThemedColor(DesignR.attr.colorSubtlePill)
            boxStrokeColor = primary
            setBoxStrokeColorStateList(ColorStateList(
                arrayOf(intArrayOf(android.R.attr.state_focused), intArrayOf()),
                intArrayOf(primary, outline)))
            boxStrokeWidth = dp(1)
            boxStrokeWidthFocused = dp(1)
            hint = activity.getString(DesignR.string.custom_subscription_name_hint)
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                topMargin = gap
            }
            addView(nameInput)
        }

        val draftTitle = SubscriptionDraftTitle()
        var fillingTitle = false
        nameInput.addTextChangedListener {
            if (!fillingTitle) draftTitle.onUserEdit()
        }
        urlInput.addTextChangedListener { value ->
            val suggested = draftTitle.suggestedText(deriveHostFromUrl(value?.toString().orEmpty()))
            if (suggested != null && suggested != nameInput.text?.toString()) {
                fillingTitle = true
                try { nameInput.setText(suggested) } finally { fillingTitle = false }
            }
        }

        fun textButton() =
            activity.layoutInflater.inflate(DesignR.layout.profile_ui_text_button, null) as MaterialButton
        var selectedIntervalIndex = INTERVAL_OPTIONS.lastIndex // Existing 24 hour default.
        val interval = textButton().apply {
            gravity = Gravity.START or Gravity.CENTER_VERTICAL
            iconGravity = MaterialButton.ICON_GRAVITY_END
            iconSize = dp(20)
            iconTint = ColorStateList.valueOf(secondary)
            setIconResource(DesignR.drawable.ic_profile_expand)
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
            addView(interval)
        }
        val more = textButton().apply {
            setText(DesignR.string.profile_ui_import_advanced)
            setTextColor(secondary)
            textSize = 14f
            iconSize = dp(16)
            iconGravity = MaterialButton.ICON_GRAVITY_TEXT_END
            iconTint = ColorStateList.valueOf(secondary)
            setIconResource(DesignR.drawable.ic_profile_expand)
            setOnClickListener {
                val open = extra.visibility == View.GONE
                extra.visibility = if (open) View.VISIBLE else View.GONE
                setText(if (open) DesignR.string.profile_ui_import_advanced_hide else DesignR.string.profile_ui_import_advanced)
                setIconResource(if (open) DesignR.drawable.ic_profile_collapse else DesignR.drawable.ic_profile_expand)
            }
        }
        val importButton = activity.layoutInflater.inflate(DesignR.layout.profile_ui_import_button, null) as MaterialButton
        val alternate = textButton().apply {
            setText(DesignR.string.profile_ui_import_alternatives)
            setTextColor(secondary)
            textSize = 14f
        }
        val cancel = ImageButton(activity).apply {
            setImageResource(DesignR.drawable.ic_baseline_close)
            imageTintList = ColorStateList.valueOf(primary)
            contentDescription = activity.getString(DesignR.string.close)
            isFocusable = true
            val ripple = android.util.TypedValue()
            if (activity.theme.resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, ripple, true))
                setBackgroundResource(ripple.resourceId)
            else background = null
            setPadding(dp(12), dp(12), dp(12), dp(12))
        }
        val header = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(TextView(activity).apply {
                setText(DesignR.string.custom_subscription_title)
                textSize = 20f
                setTextColor(primary)
                setTypeface(Typeface.DEFAULT, Typeface.BOLD)
                ViewCompat.setAccessibilityHeading(this, true)
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(cancel, LinearLayout.LayoutParams(dp(48), dp(48)))
        }
        // Secondary actions use one quiet row on ordinary phones and stack on
        // narrow or enlarged-font layouts. The primary field is always full width.
        val actions = object : LinearLayout(activity) {
            override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                val width = MeasureSpec.getSize(widthMeasureSpec)
                val stacked = SubscriptionSheetLayout.stackSecondary(width / density,
                    resources.configuration.fontScale)
                orientation = if (stacked) VERTICAL else HORIZONTAL
                for (child in listOf(more, alternate)) {
                    (child.layoutParams as LinearLayout.LayoutParams).apply {
                        this.width = if (stacked) LinearLayout.LayoutParams.MATCH_PARENT else 0
                        weight = if (stacked) 0f else 1f
                    }
                }
                super.onMeasure(widthMeasureSpec, heightMeasureSpec)
            }
        }.apply {
            orientation = LinearLayout.HORIZONTAL
            addView(more, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(alternate, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        }
        val fileImport = textButton().apply {
            setText(DesignR.string.subscription_import_file)
            minHeight = dp(48)
        }
        val photoQr = textButton().apply {
            setText(DesignR.string.subscription_import_image_qr)
            minHeight = dp(48)
        }
        val fields = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            isFocusableInTouchMode = true
            addView(header)
            addView(urlLayout, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = gap })
            // Naming the subscription is an ordinary task, not an advanced
            // setting. The prefilled value remains editable at all times;
            // only optional synchronization settings are collapsed.
            addView(nameLayout)
            addView(actions)
            addView(fileImport)
            addView(photoQr)
            addView(extra)
        }
        val scroll = NestedScrollView(activity).apply {
            isFillViewport = false
            isVerticalScrollBarEnabled = false
            addView(fields, FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT))
        }
        val container = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(padH, padTop, padH, padTop)
            // Header + input + advanced options may scroll in constrained space;
            // the import action never belongs to the scrolling child.
            addView(scroll, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(importButton, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = gap })
        }
        var imeBottomExtra = 0
        fun applyContainerPadding() {
            val horizontal = (SubscriptionSheetLayout.horizontalInsetDp(container.width / density) * density).toInt()
            val bottom = padTop + imeBottomExtra
            if (container.paddingStart != horizontal || container.paddingEnd != horizontal ||
                container.paddingBottom != bottom) {
                container.setPaddingRelative(horizontal, padTop, horizontal, bottom)
            }
        }
        container.addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
            if (right - left != oldRight - oldLeft) applyContainerPadding()
        }
        // The sheet is edge-to-edge on Android 11+. IME insets there do not
        // automatically resize a decorFitsSystemWindows=false content area.
        // The sheet already handles system bars, so only add the IME excess.
        if (Build.VERSION.SDK_INT >= 30) {
            ViewCompat.setOnApplyWindowInsetsListener(container) { _, insets ->
                val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
                val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
                imeBottomExtra = (keyboard.bottom - bars.bottom).coerceAtLeast(0)
                applyContainerPadding()
                insets
            }
        }
        val dialog = AppBottomSheetDialog(activity).apply {
            // Subscription URLs contain credentials. This protects screenshots,
            // screen recordings and task snapshots for the entire sheet.
            window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            setContentView(container)
            window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
                WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
        }

        alternate.setOnClickListener {
            dialog.dismiss()
            activity.startActivity(NewProfileActivity::class.intent)
        }
        cancel.setOnClickListener { dialog.dismiss() }

        // Keep input visible on recoverable failure; the sheet cannot dismiss/swipe
        // during the import and the primary action is disabled until a result arrives.
        fun chooseDocument(source: String, callback: (() -> Unit)?) {
            fileImport.isEnabled = false
            photoQr.isEnabled = false
            dialog.dismiss()
            if (callback != null) callback()
            else activity.startActivity(ProfilesActivity::class.intent.putExtra(ProfilesActivity.EXTRA_IMPORT_SOURCE, source))
        }
        fileImport.setOnClickListener { chooseDocument(ProfilesActivity.IMPORT_FILE, onFileImportRequested) }
        photoQr.setOnClickListener { chooseDocument(ProfilesActivity.IMPORT_PHOTO_QR, onPhotoQrRequested) }
        val controls = listOf<View>(urlLayout, urlInput, nameLayout, nameInput, interval, more, importButton, alternate, cancel) +
            listOf(fileImport, photoQr)
        var importingNow = false
        fun refreshImportEnabled() {
            importButton.isEnabled = !importingNow && !urlInput.text.isNullOrBlank()
        }
        urlInput.addTextChangedListener { refreshImportEnabled() }
        initialUrl?.let(::normalizePastedSubscriptionLink)?.let { urlInput.setText(it) }
        refreshImportEnabled()
        fun setImporting(importing: Boolean) {
            importingNow = importing
            dialog.setCancelable(!importing)
            dialog.setCanceledOnTouchOutside(!importing)
            dialog.behavior.isDraggable = !importing
            controls.forEach { it.isEnabled = !importing }
            refreshImportEnabled()
            importButton.setText(if (importing) DesignR.string.custom_subscription_importing else DesignR.string.custom_subscription_import)
        }

        importButton.setOnClickListener {
            if (!importButton.isEnabled) return@setOnClickListener
            val rawUrl = urlInput.text?.toString()?.trim().orEmpty()
            val importUrl = normalizePastedSubscriptionLink(rawUrl)
            if (importUrl == null) {
                urlInput.requestFocus()
                urlLayout.error = activity.getString(if (rawUrl.startsWith("http://", true))
                    com.github.kr328.clash.service.R.string.subscription_issue_https else DesignR.string.profile_ui_invalid_link)
                return@setOnClickListener
            }
            urlLayout.error = null
            val rawName = nameInput.text?.toString()?.trim().orEmpty()
            val finalName = rawName.ifBlank { deriveNameFromUrl(activity, importUrl) }
            val intervalMs = INTERVAL_OPTIONS[selectedIntervalIndex].second
            setImporting(true)
            // Hide the keyboard so the disabled progress action remains visible.
            val keyboard = activity.getSystemService(Context.INPUT_METHOD_SERVICE)
                as? android.view.inputmethod.InputMethodManager
            keyboard?.hideSoftInputFromWindow(urlInput.windowToken, 0)

            importCustomSubscription(
                activity = activity,
                name = finalName,
                url = importUrl,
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
                        scroll.post { scroll.scrollTo(0, 0) }
                    } else {
                        onError?.invoke(message)
                    }
                },
            )
        }

        val submitEditor = TextView.OnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_DONE) {
                if (importButton.isEnabled) importButton.performClick()
                true
            } else false
        }
        urlInput.setOnEditorActionListener(submitEditor)
        nameInput.setOnEditorActionListener(submitEditor)
        fields.requestFocus()
        dialog.setOnDismissListener { urlInput.text?.clear(); openDialogs.remove(activity) }
        openDialogs[activity] = Unit
        try {
            dialog.show()
            dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            // Ensure the mode survives BottomSheetDialog.onCreate().
            dialog.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
                WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
            ViewCompat.requestApplyInsets(container)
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
                        val existing = SubscriptionPolicy.matchManualProfile(
                            queryAll().filter { it.type == Profile.Type.Url }, url,
                            { it.source }, { it.pending }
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
                val reason = SubscriptionFailure.message(activity, failure)
                onError?.invoke(activity.getString(DesignR.string.custom_subscription_failed, reason))
            }
        }
    }

    private fun readClipboardUrl(context: Context): String? {
        return try {
            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            val item = clipboard?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)
            // A copied HTTPS URI can be used verbatim, but never dereference arbitrary
            // clipboard URIs via coerceToText/contentResolver.
            val text = (item?.text?.toString() ?: item?.uri?.toString())?.trim()
            text?.let(::normalizePastedSubscriptionLink)
        } catch (_: Exception) {
            null
        }
    }

    private fun deriveNameFromUrl(context: Context, url: String): String {
        return deriveHostFromUrl(url) ?: context.getString(DesignR.string.custom_subscription_default_name)
    }
}
