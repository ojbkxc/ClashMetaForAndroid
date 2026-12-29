package com.github.kr328.clash

import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.common.util.setUUID
import com.github.kr328.clash.common.util.uuid
import com.github.kr328.clash.design.PropertiesDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.service.SubscriptionFailure
import kotlinx.coroutines.CancellationException
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.withProfile
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import com.github.kr328.clash.design.R

class PropertiesActivity : BaseActivity<PropertiesDesign>() {
    private var canceled: Boolean = false
    private lateinit var original: Profile

    override suspend fun main() {
        setResult(RESULT_CANCELED)

        val uuid = intent.uuid ?: return finish()
        val design = PropertiesDesign(this)

        original = withProfile { queryByUUID(uuid) } ?: return finish()

        design.profile = original

        setContentDesign(design)

        defer {
            canceled = true

            withProfile { release(uuid) }
        }

        onBackPressedDispatcher.addCallback(this, object : androidx.activity.OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                design.apply {
                    launch {
                        if (!progressing) {
                            if (original == profile || requestExitWithoutSaving()) {
                                isEnabled = false
                                finish()
                            }
                        }
                    }
                }
            }
        })

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStop -> {
                            val profile = design.profile

                            if (!canceled && !isFinishing && profile != original) {
                                withProfile {
                                    patch(profile.uuid, profile.name, profile.source, profile.interval)
                                }
                            }
                        }
                        Event.ServiceRecreated -> {
                            finish()
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        PropertiesDesign.Request.BrowseFiles -> {
                            startActivity(FilesActivity::class.intent.setUUID(uuid))
                        }
                        PropertiesDesign.Request.Commit -> {
                            try {
                                design.verifyAndCommit()
                            } finally {
                                if (!isFinishing) design.allowCommitRetry()
                            }
                        }
                    }
                }
            }
        }
    }

    private suspend fun PropertiesDesign.verifyAndCommit() {
        val draft = profile
        when {
            draft.name.isBlank() -> {
                showToast(R.string.empty_name, ToastDuration.Long)
            }
            draft.type != Profile.Type.File && draft.source.isBlank() -> {
                showToast(R.string.invalid_url, ToastDuration.Long)
            }
            else -> {
                try {
                    withProcessing { updateStatus ->
                        withProfile {
                            patch(draft.uuid, draft.name, draft.source, draft.interval)

                            coroutineScope {
                                commit(draft.uuid) {
                                    launch {
                                        updateStatus(it)
                                    }
                                }
                            }

                            // Atomically activate only if there is still no selection.
                            // A concurrent user choice wins over this default.
                            setActiveIfCurrent(draft.uuid, null)
                        }
                    }

                    setResult(RESULT_OK)

                    finish()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (e: Exception) {
                    showToast(SubscriptionFailure.message(this@PropertiesActivity, e), ToastDuration.Long)
                }
            }
        }
    }
}