package com.github.kr328.clash

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.common.util.setUUID
import com.github.kr328.clash.common.util.ticker
import com.github.kr328.clash.design.ProfilesDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.withProfile
import com.github.kr328.clash.service.SubscriptionFailure
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import java.util.*
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.R

class ProfilesActivity : BaseActivity<ProfilesDesign>() {
    override suspend fun main() {
        val design = ProfilesDesign(this)

        setContentDesign(design)

        val ticker = ticker(TimeUnit.MINUTES.toMillis(1))

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStart, Event.ProfileChanged, Event.ProfileUpdateCompleted, Event.ProfileUpdateFailed -> {
                            design.fetch()
                        }
                        Event.ActivityStop -> design.clearUpdateFeedback()
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        ProfilesDesign.Request.Create -> {
                            CustomSubscriptionDialog.show(
                                activity = this@ProfilesActivity,
                                onImported = { name ->
                                    design.showToast(
                                        getString(R.string.custom_subscription_success, name),
                                        ToastDuration.Short
                                    )
                                    events.trySend(Event.ProfileChanged)
                                },
                                onDuplicateSwitched = { name ->
                                    design.showToast(getString(R.string.custom_subscription_duplicate_switched, name), ToastDuration.Short)
                                    events.trySend(Event.ProfileChanged)
                                },
                                onError = { msg ->
                                    design.showToast(msg, ToastDuration.Long)
                                }
                            )
                        }
                        ProfilesDesign.Request.UpdateAll -> {
                            try {
                                withProfile {
                                    val targets = queryAll().filter { it.imported && it.type != Profile.Type.File }
                                    check(targets.isNotEmpty()) { "subscription:changed" }
                                    targets.forEach { profile ->
                                        val requested = withContext(Dispatchers.Main) {
                                            design.markUpdateRequested(profile.uuid)
                                        }
                                        if (requested) {
                                            try {
                                                update(profile.uuid)
                                            } catch (failure: Exception) {
                                                withContext(Dispatchers.Main) {
                                                    design.finishUpdateFeedback(profile.uuid)
                                                }
                                                throw failure
                                            }
                                        }
                                    }
                                }
                                design.showToast(R.string.profile_ui_update_requested, ToastDuration.Short)
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                // The earlier rows may already have been scheduled. Do not
                                // imply that none started, or repeat them automatically.
                                design.showToast(
                                    getString(R.string.profile_ui_update_all_request_failed,
                                        SubscriptionFailure.message(this@ProfilesActivity, failure)),
                                    ToastDuration.Long
                                )
                            } finally {
                                withContext(Dispatchers.Main) { design.finishUpdateAll() }
                            }
                        }
                        is ProfilesDesign.Request.Update -> {
                            val profile = it.profile
                            if (!design.markUpdateRequested(profile.uuid)) return@onReceive
                            try {
                                withProfile {
                                    check(queryByUUID(profile.uuid)?.let { it.imported && it.type != Profile.Type.File } == true) {
                                        "subscription:changed"
                                    }
                                    update(profile.uuid)
                                }
                                design.showToast(R.string.profile_ui_update_requested, ToastDuration.Short)
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                design.finishUpdateFeedback(profile.uuid)
                                design.showToast(
                                    getString(R.string.toast_profile_updated_failed, profile.name,
                                        SubscriptionFailure.message(this@ProfilesActivity, failure)),
                                    ToastDuration.Long
                                ) {
                                    setAction(R.string.edit) {
                                        startActivity(PropertiesActivity::class.intent.setUUID(profile.uuid))
                                    }
                                }
                            }
                        }
                        is ProfilesDesign.Request.Delete -> {
                            design.safeAction {
                                withProfile { delete(it.profile.uuid) }
                                design.fetch()
                            }
                        }
                        is ProfilesDesign.Request.Edit -> {
                            design.safeAction {
                                checkNotNull(withProfile { queryByUUID(it.profile.uuid) }) { "subscription:changed" }
                                startActivity(PropertiesActivity::class.intent.setUUID(it.profile.uuid))
                            }
                        }
                        is ProfilesDesign.Request.Active -> {
                            design.safeAction {
                                val current = withProfile { queryByUUID(it.profile.uuid) }
                                    ?: error("subscription:changed")
                                if (!current.imported) design.requestSave(current)
                                else if (!current.active) {
                                    withProfile {
                                        check(setActiveIfCurrent(current.uuid, queryActive()?.uuid)) { "subscription:changed" }
                                    }
                                    design.fetch()
                                }
                            }
                        }
                        is ProfilesDesign.Request.Duplicate -> {
                            design.safeAction {
                                val uuid = withProfile { clone(it.profile.uuid) }
                                startActivity(PropertiesActivity::class.intent.setUUID(uuid))
                            }
                        }
                    }
                }
                if (activityStarted) {
                    ticker.onReceive {
                        design.updateElapsed()
                    }
                }
            }
        }
    }

    private suspend fun ProfilesDesign.fetch() {
        safeAction { patchProfiles(withProfile { queryAll() }) }
    }

    private suspend fun ProfilesDesign.safeAction(operation: suspend () -> Unit) {
        try {
            operation()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            showToast(SubscriptionFailure.message(this@ProfilesActivity, failure), ToastDuration.Long)
        }
    }

    override fun onStop() {
        design?.clearUpdateFeedback()
        super.onStop()
    }

    override fun onProfileUpdateCompleted(uuid: UUID?) {
        super.onProfileUpdateCompleted(uuid)
        if (uuid == null) return
        design?.finishUpdateFeedback(uuid)
        launch {
            // The subscription may have been removed after the worker sent its result.
            val name = withProfile { queryByUUID(uuid)?.name } ?: return@launch
            design?.showToast(
                getString(R.string.toast_profile_updated_complete, name),
                ToastDuration.Long
            )
        }
    }
    override fun onProfileUpdateFailed(uuid: UUID?, reason: String?) {
        super.onProfileUpdateFailed(uuid, reason)
        if (uuid == null) return
        design?.finishUpdateFeedback(uuid)
        launch {
            // The subscription may have been removed after the worker sent its result.
            val name = withProfile { queryByUUID(uuid)?.name } ?: return@launch
            design?.showToast(
                getString(R.string.toast_profile_updated_failed, name, reason ?: getString(SubscriptionFailure.Unknown.messageId)),
                ToastDuration.Long
            ){
                setAction(R.string.edit) {
                    startActivity(PropertiesActivity::class.intent.setUUID(uuid))
                }
            }
        }
    }
}