package com.github.kr328.clash.design

import com.google.android.material.dialog.MaterialAlertDialogBuilder
import android.app.Dialog
import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.animation.ObjectAnimator
import android.animation.ValueAnimator
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.view.animation.LinearInterpolator
import java.util.UUID
import com.github.kr328.clash.design.adapter.ProfileAdapter
import com.github.kr328.clash.design.databinding.DesignProfilesBinding
import com.github.kr328.clash.design.databinding.DialogProfilesMenuBinding
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.model.ProfileManagementLayout
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.util.*
import com.github.kr328.clash.service.model.Profile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class ProfilesDesign(context: Context) : Design<ProfilesDesign.Request>(context) {
    sealed class Request {
        object UpdateAll : Request()
        object Create : Request()
        object ImportFile : Request()
        object ReadPhotoQr : Request()
        data class Share(val profile: Profile) : Request()
        data class Details(val profile: Profile) : Request()
        data class ViewConfig(val profile: Profile) : Request()
        data class ExportConfig(val profile: Profile) : Request()
        data class Active(val profile: Profile) : Request()
        data class Update(val profile: Profile) : Request()
        data class Edit(val profile: Profile) : Request()
        data class Duplicate(val profile: Profile) : Request()
        data class Delete(val profile: Profile) : Request()
    }

    private val binding = DesignProfilesBinding
        .inflate(context.layoutInflater, context.root, false)
    private val adapter = ProfileAdapter(context, this::requestActive, this::showMenu)

    private val allUpdating: Boolean get() = adapter.states.allUpdating
    private var rotateAnimation: ObjectAnimator? = null

    override val root: View
        get() = binding.root

    suspend fun patchProfiles(profiles: List<Profile>) {
        adapter.apply {
            patchDataSet(this::profiles, profiles, id = { it.uuid })
        }

        val updatableIds = withContext(Dispatchers.Default) {
            profiles.asSequence().filter { it.imported && it.type != Profile.Type.File }
                .map { it.uuid }.toSet()
        }

        withContext(Dispatchers.Main) {
            adapter.refreshFeedback(adapter.states.retainExisting(updatableIds))
            changeUpdateAllButtonStatus()
            binding.emptyProfiles.visibility = if (profiles.isEmpty()) View.VISIBLE else View.GONE
            binding.addLayout.visibility = if (profiles.isEmpty()) View.GONE else View.VISIBLE
            updateAddPresentation()
            binding.updateView.visibility = if (updatableIds.isNotEmpty()) View.VISIBLE else View.GONE
        }
    }

    suspend fun requestSave(profile: Profile) {
        showToast(R.string.active_unsaved_tips, ToastDuration.Long) {
            setAction(R.string.edit) {
                requests.trySend(Request.Edit(profile))
            }
        }
    }

    fun updateElapsed() {
        adapter.updateElapsed()
        adapter.refreshFeedback(adapter.states.expire(SystemClock.elapsedRealtime()))
        changeUpdateAllButtonStatus()
    }

    /** A request was made; this does not assert that the asynchronous worker has started. */
    fun markUpdateRequested(uuid: UUID): Boolean {
        if (!adapter.states.request(uuid, SystemClock.elapsedRealtime())) return false
        adapter.refreshFeedback(setOf(uuid))
        changeUpdateAllButtonStatus()
        return true
    }

    fun finishUpdateFeedback(uuid: UUID) {
        if (adapter.states.settle(uuid)) adapter.refreshFeedback(setOf(uuid))
        changeUpdateAllButtonStatus()
    }

    fun clearUpdateFeedback() {
        adapter.refreshFeedback(adapter.states.clear())
        changeUpdateAllButtonStatus()
    }

    init {
        binding.self = this

        binding.activityBarLayout.applyFrom(context)
        binding.profileToolbarBody.limitReadableWidth()
        binding.profileEmptyBody.limitReadableWidth()
        binding.mainList.recyclerList.limitReadableWidth()
        binding.profileToolbarBody.addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
            if (right - left != oldRight - oldLeft) updateAddPresentation()
        }
        updateAddPresentation()
        root.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = changeUpdateAllButtonStatus()
            override fun onViewDetachedFromWindow(v: View) {
                rotateAnimation?.cancel()
                rotateAnimation = null
                binding.updateView.rotation = 0f
            }
        })

        binding.mainList.recyclerList.also {
            it.bindAppBarElevation(binding.activityBarLayout)
            it.applyLinearAdapter(context, adapter)
            // Updating an allowance or status should not flash the entire card.
            (it.itemAnimator as? androidx.recyclerview.widget.SimpleItemAnimator)?.supportsChangeAnimations = false
        }
    }

    private fun updateAddPresentation() {
        val body = binding.profileToolbarBody
        val density = body.resources.displayMetrics.density
        val width = (body.width - body.paddingStart - body.paddingEnd).coerceAtLeast(0) / density
        val compact = ProfileManagementLayout.useCompactAdd(width, body.resources.configuration.fontScale)
        val textVisibility = if (compact) View.GONE else View.VISIBLE
        val iconVisibility = if (compact) View.VISIBLE else View.GONE
        if (binding.addView.visibility != textVisibility) binding.addView.visibility = textVisibility
        if (binding.addCompactView.visibility != iconVisibility) binding.addCompactView.visibility = iconVisibility
    }

    private fun showMenu(profile: Profile) {
        val dialog = AppBottomSheetDialog(context)

        val binding = DialogProfilesMenuBinding
            .inflate(context.layoutInflater, dialog.window?.decorView as ViewGroup?, false)

        binding.master = this
        binding.self = dialog
        binding.profile = profile
        binding.updateRequested = adapter.states.isRequested(profile.uuid)
        binding.profileMenuBody.limitReadableWidth()

        dialog.setContentView(binding.root)
        dialog.show()
    }

    fun requestUpdateAll() {
        if (allUpdating) return
        adapter.states.dispatchingAll = true
        changeUpdateAllButtonStatus()
        if (!requests.trySend(Request.UpdateAll).isSuccess) finishUpdateAll()
    }

    fun finishUpdateAll() {
        adapter.states.dispatchingAll = false
        changeUpdateAllButtonStatus()
    }

    fun requestCreate() {
        requests.trySend(Request.Create)
    }

    private fun requestActive(profile: Profile) {
        requests.trySend(Request.Active(profile))
    }

    fun requestUpdate(dialog: Dialog, profile: Profile) {
        if (!adapter.states.isRequested(profile.uuid)) requests.trySend(Request.Update(profile))
        dialog.dismiss()
    }

    fun requestEdit(dialog: Dialog, profile: Profile) {
        requests.trySend(Request.Edit(profile))

        dialog.dismiss()
    }

    fun requestDuplicate(dialog: Dialog, profile: Profile) {
        requests.trySend(Request.Duplicate(profile))

        dialog.dismiss()
    }

    fun requestShare(dialog: Dialog, profile: Profile) {
        dialog.dismiss()
        MaterialAlertDialogBuilder(context).setTitle(R.string.subscription_share_title)
            .setMessage(R.string.subscription_share_confirm)
            .setNegativeButton(android.R.string.cancel,null)
            .setPositiveButton(android.R.string.ok) { _,_ -> requests.trySend(Request.Share(profile)) }
            .show()
    }

    fun requestDetails(dialog: Dialog, profile: Profile) {
        dialog.dismiss()
        requests.trySend(Request.Details(profile))
    }

    fun requestViewConfig(dialog: Dialog, profile: Profile) {
        dialog.dismiss()
        MaterialAlertDialogBuilder(context).setTitle(R.string.subscription_config_view)
            .setMessage(R.string.subscription_config_sensitive)
            .setNegativeButton(android.R.string.cancel,null)
            .setPositiveButton(android.R.string.ok) { _,_ -> requests.trySend(Request.ViewConfig(profile)) }.show()
    }

    fun requestExportConfig(dialog: Dialog, profile: Profile) {
        dialog.dismiss()
        MaterialAlertDialogBuilder(context).setTitle(R.string.subscription_config_export)
            .setMessage(R.string.subscription_config_sensitive)
            .setNegativeButton(android.R.string.cancel,null)
            .setPositiveButton(android.R.string.ok) { _,_ -> requests.trySend(Request.ExportConfig(profile)) }.show()
    }

    fun requestDelete(dialog: Dialog, profile: Profile) {
        dialog.dismiss()
        MaterialAlertDialogBuilder(context)
            .setTitle(R.string.profile_ui_remove_title)
            .setMessage(context.getString(R.string.profile_ui_remove_message, profile.name))
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.delete) { _, _ -> requests.trySend(Request.Delete(profile)) }
            .show()
    }

    private fun changeUpdateAllButtonStatus() {
        binding.updateView.isEnabled = !allUpdating
        binding.updateView.contentDescription = context.getString(
            if (allUpdating) R.string.profile_ui_waiting_update else R.string.update_all
        )
        val animationsEnabled = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            ValueAnimator.areAnimatorsEnabled()
        } else {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
        }
        if (allUpdating && animationsEnabled && root.isAttachedToWindow && root.isShown) {
            if (rotateAnimation == null) {
                rotateAnimation = ObjectAnimator.ofFloat(binding.updateView, View.ROTATION, 0f, 360f).apply {
                    duration = 1000L
                    interpolator = LinearInterpolator()
                    repeatCount = ValueAnimator.INFINITE
                    start()
                }
            }
        } else {
            rotateAnimation?.cancel()
            rotateAnimation = null
            binding.updateView.rotation = 0f
        }
    }
}
