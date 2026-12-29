package com.github.kr328.clash

import android.os.Build
import android.text.InputType
import android.view.View
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.widget.NestedScrollView
import androidx.core.widget.addTextChangedListener
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.Lifecycle
import com.github.kr328.clash.design.util.resolveThemedColor
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import com.google.android.material.progressindicator.LinearProgressIndicator
import com.google.android.material.textfield.TextInputEditText
import com.google.android.material.textfield.TextInputLayout
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import com.github.kr328.clash.design.R as DesignR

// Main-thread-only. Prevent fast repeated taps from creating overlapping credential forms.
private val activeNativeLoginDialogs = java.util.WeakHashMap<AppCompatActivity, Unit>()

/**
 * Open a native, explicitly submitted fallback login form. A successful callback must
 * mean that the account was verified and committed by the owning session, not just
 * that the password endpoint returned a token.
 *
 * No password is retained in saved state, the view is cleared after every submit/
 * dismissal, and the dialog never logs server responses or credentials.
 */
internal suspend fun showNativePanelLogin(
    activity: AppCompatActivity,
    authenticate: suspend (String, String) -> Result<Unit>,
): Boolean = withContext(Dispatchers.Main.immediate) {
    if (activity.isFinishing || activity.isDestroyed ||
        !activity.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) ||
        activeNativeLoginDialogs.containsKey(activity))
        return@withContext false
    activeNativeLoginDialogs[activity] = Unit
    try {
        coroutineScope {
            val completion = CompletableDeferred<Boolean>()
            val density = activity.resources.displayMetrics.density
            fun dp(value: Int) = (value * density + .5f).toInt()
            val errorColor = activity.resolveThemedColor(com.google.android.material.R.attr.colorError)
            val secondaryColor = activity.resolveThemedColor(DesignR.attr.colorTextSecondary)
            val primaryColor = activity.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)

            fun credentialInput(password: Boolean) = TextInputEditText(activity).apply {
                setSingleLine(true)
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or
                    (if (password) InputType.TYPE_TEXT_VARIATION_PASSWORD else InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS)
                imeOptions = (if (password) EditorInfo.IME_ACTION_DONE else EditorInfo.IME_ACTION_NEXT) or
                    EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_FLAG_NO_EXTRACT_UI
                isSaveEnabled = false
                isSaveFromParentEnabled = false
                if (Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
                minimumHeight = dp(56)
                textSize = 16f
            }

            val email = credentialInput(false)
            val password = credentialInput(true)
            fun field(label: Int, input: TextInputEditText) =
                TextInputLayout(activity, null, com.google.android.material.R.attr.textInputOutlinedStyle).apply {
                    hint = activity.getString(label)
                    boxBackgroundMode = TextInputLayout.BOX_BACKGROUND_OUTLINE
                    val radius = dp(16).toFloat()
                    setBoxCornerRadii(radius, radius, radius, radius)
                    isSaveEnabled = false
                    isSaveFromParentEnabled = false
                    addView(input, LinearLayout.LayoutParams(-1, -2))
                    layoutParams = LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(12) }
                }

            val emailField = field(R.string.native_panel_login_email, email)
            val passwordField = field(R.string.native_panel_login_password, password)
            // Intentionally no reveal-password affordance; typing remains masked even with the IME.
            val progress = LinearProgressIndicator(activity).apply {
                isIndeterminate = true
                visibility = View.GONE
                layoutParams = LinearLayout.LayoutParams(-1, dp(4)).apply { topMargin = dp(16) }
            }
            val status = TextView(activity).apply {
                textSize = 14f
                visibility = View.GONE
                ViewCompat.setAccessibilityLiveRegion(this, ViewCompat.ACCESSIBILITY_LIVE_REGION_POLITE)
                layoutParams = LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(10) }
            }
            val content = LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL
                setPaddingRelative(dp(24), dp(6), dp(24), dp(8))
                addView(TextView(activity).apply {
                    text = activity.getString(R.string.native_panel_login_description)
                    textSize = 14f
                    setTextColor(secondaryColor)
                }, LinearLayout.LayoutParams(-1, -2))
                addView(emailField)
                addView(passwordField)
                addView(progress)
                addView(status)
            }
            val scroll = NestedScrollView(activity).apply {
                addView(content, android.widget.FrameLayout.LayoutParams(-1, -2))
                isFillViewport = true
            }
            val dialog = MaterialAlertDialogBuilder(activity)
                .setTitle(R.string.native_panel_login_title)
                .setView(scroll)
                .setNegativeButton(android.R.string.cancel, null)
                // Override the default auto-dismiss; return only after a verified commit.
                .setPositiveButton(R.string.native_panel_login_submit, null)
                .create()
            var request: Job? = null
            var busy = false

            fun hideError() {
                emailField.error = null
                passwordField.error = null
                if (!busy) status.visibility = View.GONE
            }

            email.addTextChangedListener { if (!busy) hideError() }
            password.addTextChangedListener { if (!busy) hideError() }

            fun setBusy(value: Boolean) {
                busy = value
                email.isEnabled = !value
                password.isEnabled = !value
                dialog.getButton(android.content.DialogInterface.BUTTON_POSITIVE)?.isEnabled = !value
                progress.visibility = if (value) View.VISIBLE else View.GONE
                if (value) {
                    status.setTextColor(secondaryColor)
                    status.text = activity.getString(R.string.native_panel_login_checking)
                    status.visibility = View.VISIBLE
                } else {
                    status.visibility = View.GONE
                }
            }

            fun showFailure(code: String?) {
                val message = when (NativePanelLoginInput.failure(code)) {
                    NativePanelLoginInput.Failure.Credentials -> R.string.native_panel_login_error_credentials
                    NativePanelLoginInput.Failure.Challenge -> R.string.native_panel_login_error_challenge
                    NativePanelLoginInput.Failure.RateLimited -> R.string.native_panel_login_error_rate
                    NativePanelLoginInput.Failure.Rejected -> R.string.native_panel_login_error_rejected
                    NativePanelLoginInput.Failure.Unavailable -> R.string.native_panel_login_error_connection
                    NativePanelLoginInput.Failure.Certificate -> R.string.native_panel_login_error_certificate
                    NativePanelLoginInput.Failure.Storage -> R.string.native_panel_login_error_storage
                    NativePanelLoginInput.Failure.AccountMismatch -> R.string.native_panel_login_error_account_mismatch
                    NativePanelLoginInput.Failure.AccountChanged -> R.string.native_panel_login_error_account_changed
                    NativePanelLoginInput.Failure.InvalidResponse -> R.string.native_panel_login_error_response
                    NativePanelLoginInput.Failure.Unknown -> R.string.native_panel_login_error_generic
                }
                status.setTextColor(errorColor)
                status.setText(message)
                status.visibility = View.VISIBLE
                password.requestFocus()
            }

            fun submit() {
                if (busy || completion.isCompleted || activity.isFinishing || activity.isDestroyed ||
                    !activity.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) || !dialog.isShowing) return
                hideError()
                val enteredEmail = email.text?.toString()?.trim().orEmpty()
                val enteredPassword = password.text?.toString().orEmpty()
                when (NativePanelLoginInput.issue(enteredEmail, enteredPassword)) {
                    NativePanelLoginInput.Issue.Email -> {
                        emailField.error = activity.getString(R.string.native_panel_login_error_email)
                        email.requestFocus()
                        return
                    }
                    NativePanelLoginInput.Issue.Password -> {
                        passwordField.error = activity.getString(R.string.native_panel_login_error_password)
                        password.requestFocus()
                        return
                    }
                    null -> Unit
                }
                setBusy(true)
                password.text?.clear()
                request = launch {
                    try {
                        val result = try {
                            authenticate(enteredEmail, enteredPassword)
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (_: Exception) {
                            // Unknown exceptions may contain credentials, URLs or raw server messages.
                            Result.failure(IllegalStateException("panel:unknown"))
                        }
                        ensureActive()
                        // Never accept a cancellation hidden inside Result as an ordinary error.
                        val failure = result.exceptionOrNull()
                        if (failure is CancellationException) throw failure
                        if (completion.isCompleted || !dialog.isShowing) return@launch
                        if (result.isSuccess) {
                            completion.complete(true)
                            dialog.dismiss()
                        } else {
                            setBusy(false)
                            showFailure(failure?.message)
                        }
                    } catch (cancelled: CancellationException) {
                        if (!completion.isCompleted) completion.cancel(cancelled)
                        throw cancelled
                    }
                }
            }

            fun abandon() {
                // Never cancel a successful commit's coroutine merely because
                // its own success path dismissed the dialog.
                if (!completion.isCompleted) {
                    request?.cancel()
                    completion.complete(false)
                }
                password.text?.clear()
                email.text?.clear()
            }

            val observer = object : DefaultLifecycleObserver {
                // A stopped/destroyed Activity must not retain a credential form or
                // finish a stale login once the user has left the screen.
                override fun onStop(owner: LifecycleOwner) {
                    abandon()
                    if (dialog.isShowing) dialog.dismiss()
                }
                override fun onDestroy(owner: LifecycleOwner) = onStop(owner)
            }
            dialog.setOnDismissListener { abandon() }
            try {
                // Set secure on the window before showing; prevents ordinary
                // task-switcher snapshots and Android screenshot capture.
                dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
                activity.lifecycle.addObserver(observer)
                if (!completion.isCompleted) {
                    dialog.show()
                    dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
                    dialog.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
                    dialog.getButton(android.content.DialogInterface.BUTTON_POSITIVE)?.apply {
                        minimumHeight = dp(48)
                        setTextColor(primaryColor)
                        setOnClickListener { submit() }
                    }
                    dialog.getButton(android.content.DialogInterface.BUTTON_NEGATIVE)?.minimumHeight = dp(48)
                    email.setOnEditorActionListener { _, action, _ ->
                        if (action == EditorInfo.IME_ACTION_NEXT) password.requestFocus() else false
                    }
                    password.setOnEditorActionListener { _, action, _ ->
                        if (action == EditorInfo.IME_ACTION_DONE) {
                            submit()
                            true
                        } else false
                    }
                }
                completion.await()
            } finally {
                activity.lifecycle.removeObserver(observer)
                dialog.setOnDismissListener(null)
                abandon()
                if (dialog.isShowing) dialog.dismiss()
            }
        }
    } finally {
        activeNativeLoginDialogs.remove(activity)
    }
}
