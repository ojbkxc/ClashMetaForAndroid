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
                        Event.ActivityStart, Event.ProfileChanged -> {
                            design.fetch()
                        }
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
                                    design.fetch()
                                },
                                onDuplicateSwitched = { name ->
                                    design.showToast(getString(R.string.custom_subscription_duplicate_switched, name), ToastDuration.Short)
                                    design.fetch()
                                },
                                onError = { msg ->
                                    design.showToast(msg, ToastDuration.Long)
                                }
                            )
                        }
                        ProfilesDesign.Request.UpdateAll -> {
                            try {
                                withProfile {
                                    queryAll().forEach { profile ->
                                        if (profile.imported && profile.type != Profile.Type.File)
                                            update(profile.uuid)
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
                                        getString(SubscriptionFailure.from(failure).messageId)),
                                    ToastDuration.Long
                                )
                            } finally {
                                withContext(Dispatchers.Main) { design.finishUpdateAll() }
                            }
                        }
                        is ProfilesDesign.Request.Update -> {
                            val profile = it.profile
                            try {
                                withProfile { update(profile.uuid) }
                                design.showToast(R.string.profile_ui_update_requested, ToastDuration.Short)
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                design.showToast(
                                    getString(R.string.toast_profile_updated_failed, profile.name,
                                        getString(SubscriptionFailure.from(failure).messageId)),
                                    ToastDuration.Long
                                ) {
                                    setAction(R.string.edit) {
                                        startActivity(PropertiesActivity::class.intent.setUUID(profile.uuid))
                                    }
                                }
                            }
                        }
                        is ProfilesDesign.Request.Delete ->
                            withProfile { delete(it.profile.uuid) }
                        is ProfilesDesign.Request.Edit ->
                            startActivity(PropertiesActivity::class.intent.setUUID(it.profile.uuid))
                        is ProfilesDesign.Request.Active -> {
                            withProfile {
                                if (it.profile.imported)
                                    setActive(it.profile)
                                else
                                    design.requestSave(it.profile)
                            }
                        }
                        is ProfilesDesign.Request.Duplicate -> {
                            val uuid = withProfile { clone(it.profile.uuid) }

                            startActivity(PropertiesActivity::class.intent.setUUID(uuid))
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
        withProfile {
            patchProfiles(queryAll())
        }
    }

    override fun onProfileUpdateCompleted(uuid: UUID?) {
        if(uuid == null)
            return;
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
        if(uuid == null)
            return;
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