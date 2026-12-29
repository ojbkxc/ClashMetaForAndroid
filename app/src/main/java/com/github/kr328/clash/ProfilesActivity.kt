package com.github.kr328.clash

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.view.WindowManager
import android.widget.TextView
import androidx.core.widget.NestedScrollView
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import com.github.kr328.clash.design.component.SubscriptionShareDialog
import com.github.kr328.clash.design.component.SubscriptionQrReader
import com.github.kr328.clash.design.component.NodeShareQrEncoder
import com.github.kr328.clash.design.dialog.withModelProgressBar
import com.github.kr328.clash.design.model.ProfileAllowancePresentation
import com.github.kr328.clash.design.model.NodeShareImport
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.remote.FilesClient
import java.text.DateFormat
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
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import java.util.*
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.R

class ProfilesActivity : BaseActivity<ProfilesDesign>() {
    companion object {
        internal const val EXTRA_IMPORT_SOURCE = "com.lxseek.alpha.extra.SUBSCRIPTION_IMPORT_SOURCE"
        internal const val IMPORT_FILE = "file"
        internal const val IMPORT_PHOTO_QR = "photo_qr"
    }
    override suspend fun main() {
        val design = ProfilesDesign(this)

        setContentDesign(design)
        // This extra comes only from the user's explicit choice in the home
        // import sheet. Clear it consumed; recreation must not re-open SAF.
        val initial = intent.getStringExtra(EXTRA_IMPORT_SOURCE)
        intent.removeExtra(EXTRA_IMPORT_SOURCE)
        when (initial) {
            IMPORT_FILE -> design.requests.trySend(ProfilesDesign.Request.ImportFile)
            IMPORT_PHOTO_QR -> design.requests.trySend(ProfilesDesign.Request.ReadPhotoQr)
        }

        val ticker = ticker(TimeUnit.MINUTES.toMillis(1))

        fun showImport(initialUrl:String? = null) {
            CustomSubscriptionDialog.show(
                activity = this@ProfilesActivity,
                onImported = { name ->
                    design.showToast(getString(R.string.custom_subscription_success,name), ToastDuration.Short)
                    events.trySend(Event.ProfileChanged)
                },
                onDuplicateSwitched = { name ->
                    design.showToast(getString(R.string.custom_subscription_duplicate_switched,name), ToastDuration.Short)
                    events.trySend(Event.ProfileChanged)
                },
                onError = { message -> design.showToast(message, ToastDuration.Long) },
                initialUrl = initialUrl,
                onFileImportRequested = { design.requests.trySend(ProfilesDesign.Request.ImportFile) },
                onPhotoQrRequested = { design.requests.trySend(ProfilesDesign.Request.ReadPhotoQr) },
            )
        }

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
                        ProfilesDesign.Request.Create -> showImport()
                        ProfilesDesign.Request.ImportFile -> {
                            val uri = try { startActivityForResult(ActivityResultContracts.OpenDocument(),
                                arrayOf("text/*","application/yaml","application/x-yaml","application/json","application/octet-stream")) }
                            catch (cancelled: CancellationException) { throw cancelled }
                            catch (_: Exception) { design.showToast(R.string.subscription_file_failed,ToastDuration.Long); null }
                            if (uri != null) {
                                try {
                                    var name: String? = null
                                    withModelProgressBar {
                                        configure { isIndeterminate = true; text = getString(R.string.custom_subscription_importing) }
                                        name = SubscriptionDocumentImport.importFile(this@ProfilesActivity,uri,
                                            getString(R.string.subscription_file_name))
                                    }
                                    design.fetch()
                                    name?.let { design.showToast(getString(R.string.custom_subscription_success,it),ToastDuration.Short) }
                                } catch (cancelled: CancellationException) { throw cancelled }
                                catch (_: Exception) { design.showToast(R.string.subscription_file_failed,ToastDuration.Long) }
                            }
                        }
                        ProfilesDesign.Request.ReadPhotoQr -> {
                            val uri = try { startActivityForResult(ActivityResultContracts.OpenDocument(),arrayOf("image/*")) }
                            catch (cancelled: CancellationException) { throw cancelled }
                            catch (_: Exception) { design.showToast(R.string.subscription_image_failed,ToastDuration.Long); null }
                            if (uri != null) {
                                var result: SubscriptionQrReader.Result = SubscriptionQrReader.Result.Invalid
                                try {
                                    withModelProgressBar {
                                        configure { isIndeterminate = true; text = getString(R.string.subscription_image_reading) }
                                        result = SubscriptionDocumentImport.scanPhoto(this@ProfilesActivity,uri)
                                    }
                                } catch (cancelled: CancellationException) { throw cancelled }
                                catch (_: Exception) { result = SubscriptionQrReader.Result.Invalid }
                                when (val decoded = result) {
                                    is SubscriptionQrReader.Result.Subscription -> showImport(decoded.source)
                                    is SubscriptionQrReader.Result.Node -> {
                                        if (!NodeShareImport.supports(decoded.source,decoded.protocol,Clash.isRust)) {
                                            design.showToast(R.string.subscription_node_qr_core_unsupported,ToastDuration.Long)
                                        } else if (confirmNodeImport(decoded.protocol) && activityStarted) {
                                            try {
                                                var name: String? = null
                                                withModelProgressBar {
                                                    configure { isIndeterminate = true; text = getString(R.string.custom_subscription_importing) }
                                                    name = SubscriptionDocumentImport.importNode(this@ProfilesActivity,decoded,
                                                        getString(R.string.subscription_node_qr_name))
                                                }
                                                design.fetch()
                                                name?.let { design.showToast(getString(R.string.custom_subscription_success,it),ToastDuration.Short) }
                                            } catch (cancelled: CancellationException) { throw cancelled }
                                            catch (error: Exception) {
                                                design.showToast(getString(R.string.subscription_node_qr_import_failed,
                                                    SubscriptionFailure.message(this@ProfilesActivity,error)),ToastDuration.Long)
                                            }
                                        }
                                    }
                                    SubscriptionQrReader.Result.NodeUnsupported -> design.showToast(R.string.subscription_node_qr_unsupported,ToastDuration.Long)
                                    SubscriptionQrReader.Result.Invalid -> design.showToast(R.string.subscription_image_failed,ToastDuration.Long)
                                }
                            }
                        }
                        is ProfilesDesign.Request.Share -> {
                            try {
                                val original = it.profile
                                val current = withProfile { queryByUUID(original.uuid) }
                                val allowed = current != null && current.type == Profile.Type.Url &&
                                    current.imported && !current.pending && current.source == original.source &&
                                    NodeShareQrEncoder.validSubscription(current.source)
                                if (!activityStarted || !allowed || current == null ||
                                    !SubscriptionShareDialog.show(this@ProfilesActivity,current.source))
                                    design.showToast(R.string.subscription_share_unavailable,ToastDuration.Long)
                            } catch (cancelled: CancellationException) { throw cancelled }
                            catch (_: Exception) { design.showToast(R.string.subscription_share_unavailable,ToastDuration.Long) }
                        }
                        is ProfilesDesign.Request.Details -> {
                            try {
                                val profile = withProfile { queryByUUID(it.profile.uuid) }
                                if (profile != null && activityStarted) showProfileDetails(profile)
                            } catch (cancelled: CancellationException) { throw cancelled }
                            catch (_: Exception) { design.showToast(R.string.subscription_config_failed,ToastDuration.Long) }
                        }
                        is ProfilesDesign.Request.ViewConfig -> {
                            try {
                                val bytes = readDownloadedConfig(it.profile)
                                val text = try {
                                    if (bytes.size > 256 * 1024) throw java.io.IOException("Use export for a large configuration")
                                    bytes.toString(Charsets.UTF_8)
                                } finally { bytes.fill(0) }
                                if (activityStarted) showSensitiveConfig(text)
                            } catch (cancelled: CancellationException) { throw cancelled }
                            catch (_: Exception) { design.showToast(R.string.subscription_config_failed,ToastDuration.Long) }
                        }
                        is ProfilesDesign.Request.ExportConfig -> {
                            val profile = it.profile
                            val destination = try { startActivityForResult(ActivityResultContracts.CreateDocument("application/yaml"),"config.yaml") }
                            catch (cancelled: CancellationException) { throw cancelled }
                            catch (_: Exception) { design.showToast(R.string.subscription_config_failed,ToastDuration.Long); null }
                            if (destination != null) try {
                                val bytes = readDownloadedConfig(profile)
                                try {
                                    withContext(Dispatchers.IO) {
                                        val stream = contentResolver.openOutputStream(destination,"rwt")
                                            ?: throw java.io.IOException("Export unavailable")
                                        stream.use { it.write(bytes) }
                                    }
                                } finally { bytes.fill(0) }
                                design.showToast(R.string.subscription_config_exported,ToastDuration.Short)
                            } catch (cancelled: CancellationException) { throw cancelled }
                            catch (_: Exception) { design.showToast(R.string.subscription_config_failed,ToastDuration.Long) }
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

    /** Display only a fixed protocol name; the URI/credentials never enter
     * dialog text, extras, state restoration, keyboard, clipboard or logs. */
    private suspend fun confirmNodeImport(protocol: NodeShareImport.Protocol): Boolean {
        if (!activityStarted || isFinishing || isDestroyed) return false
        val label = when (protocol) {
            NodeShareImport.Protocol.Hy2 -> "HY2"
            NodeShareImport.Protocol.AnyTls -> "AnyTLS"
            NodeShareImport.Protocol.Vless -> "VLESS"
        }
        return suspendCancellableCoroutine { cont ->
            val dialog = MaterialAlertDialogBuilder(this)
                .setTitle(R.string.subscription_node_qr_title)
                .setMessage(getString(R.string.subscription_node_qr_confirm,label))
                .setPositiveButton(R.string.subscription_node_qr_action) { _, _ ->
                    if (cont.isActive) cont.resume(activityStarted && !isFinishing && !isDestroyed)
                }
                .setNegativeButton(android.R.string.cancel) { _, _ -> if (cont.isActive) cont.resume(false) }
                .create()
            val observer = object : DefaultLifecycleObserver {
                override fun onStop(owner: LifecycleOwner) { dialog.dismiss() }
            }
            dialog.setOnDismissListener {
                lifecycle.removeObserver(observer)
                if (cont.isActive) cont.resume(false)
            }
            lifecycle.addObserver(observer)
            cont.invokeOnCancellation { runOnUiThread { dialog.dismiss(); lifecycle.removeObserver(observer) } }
            dialog.show()
            dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    private suspend fun readDownloadedConfig(original: Profile): ByteArray {
        fun matches(p: Profile?) = p != null && p.imported && !p.pending &&
            p.uuid == original.uuid && p.source == original.source && p.updatedAt == original.updatedAt
        check(matches(withProfile { queryByUUID(original.uuid) }))
        val bytes = SubscriptionDocumentImport.read(this,FilesClient(this).buildDocumentUri("${original.uuid}/config.yaml"))
        if (!matches(withProfile { queryByUUID(original.uuid) })) {
            bytes.fill(0)
            throw java.io.IOException("Configuration changed")
        }
        return bytes
    }

    private fun showSensitiveConfig(text: String) {
        if (!activityStarted || isFinishing || isDestroyed) return
        val body = TextView(this).apply {
            this.text = text
            typeface = android.graphics.Typeface.MONOSPACE
            textSize = 12f
            isSaveEnabled = false
            val density = resources.displayMetrics.density
            setPadding((20 * density).toInt(),(16*density).toInt(),(20*density).toInt(),(16*density).toInt())
        }
        val dialog = MaterialAlertDialogBuilder(this)
            .setTitle(R.string.subscription_config_view)
            .setView(NestedScrollView(this).apply { addView(body) })
            .setPositiveButton(android.R.string.ok,null).create()
        val observer = object : DefaultLifecycleObserver {
            override fun onStop(owner: LifecycleOwner) { dialog.dismiss() }
        }
        dialog.setOnDismissListener { body.text = ""; lifecycle.removeObserver(observer) }
        lifecycle.addObserver(observer)
        dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        dialog.show()
        dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    private fun showProfileDetails(profile: Profile) {
        val source = getString(when(profile.type) {
            Profile.Type.Url -> R.string.subscription_detail_url
            Profile.Type.File -> R.string.subscription_detail_file
            Profile.Type.External -> R.string.subscription_detail_external
        })
        val allowance = ProfileAllowancePresentation.from(profile.upload,profile.download,profile.total)
        val detail = listOfNotNull(source,
            getString(if(profile.active) R.string.subscription_detail_active else R.string.subscription_detail_inactive),
            allowance?.let { getString(R.string.home_usage_description,
                HomeAllowanceFormat.bytes(it.used),HomeAllowanceFormat.bytes(it.total)) },
            profile.expire.takeIf { it > 0 }?.let { getString(R.string.subscription_detail_expire,DateFormat.getDateInstance().format(Date(it))) },
            if (profile.type != Profile.Type.File) getString(R.string.profile_ui_update_interval,
                if (profile.interval <= 0) getString(R.string.custom_subscription_interval_off)
                else getString(R.string.subscription_detail_minutes, TimeUnit.MILLISECONDS.toMinutes(profile.interval))) else null,
            profile.updatedAt.takeIf { it > 0 }?.let {
                getString(R.string.subscription_detail_updated,DateFormat.getDateTimeInstance().format(Date(it)))
            }).joinToString("\n")
        MaterialAlertDialogBuilder(this).setTitle(profile.name).setMessage(detail)
            .setPositiveButton(android.R.string.ok,null).show()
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