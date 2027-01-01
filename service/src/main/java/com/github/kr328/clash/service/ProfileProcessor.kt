package com.github.kr328.clash.service

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.content.Context
import android.net.Uri
import com.github.kr328.clash.common.util.AccountImportFence
import androidx.room.withTransaction
import com.github.kr328.clash.service.data.Database
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.model.FetchStatus
import com.github.kr328.clash.service.data.Imported
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.data.Pending
import com.github.kr328.clash.service.data.PendingDao
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.service.remote.IFetchObserver
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.importedDir
import com.github.kr328.clash.service.util.pendingDir
import com.github.kr328.clash.service.util.processingDir
import com.github.kr328.clash.service.util.sendProfileChanged
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Response
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.IOException
import java.util.UUID
import java.util.concurrent.TimeUnit

object ProfileProcessor {
    private val profileLock = Mutex()
    private val processLock = Mutex()
    private val httpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(5, TimeUnit.SECONDS)
            .readTimeout(5, TimeUnit.SECONDS)
            .callTimeout(8, TimeUnit.SECONDS)
            .retryOnConnectionFailure(false)
            .followRedirects(false)
            .followSslRedirects(false)
            .build()
    }

    internal suspend fun <T> edit(block: suspend () -> T): T = profileLock.withLock { block() }

    // Do not queue a small UI read behind a configuration load/disk update.
    internal fun <T : Any> tryRead(block: () -> T): T? {
        if (!profileLock.tryLock()) return null
        return try { block() } finally { profileLock.unlock() }
    }

    // History reads/commits need a Room existence check under the same
    // profile-selection lock, but must never queue behind network validation.
    internal suspend fun <T : Any> tryHistoryAccess(block: suspend () -> T): T? {
        if (!profileLock.tryLock()) return null
        return try { block() } finally { profileLock.unlock() }
    }

    // processLock owns the shared native staging directory. JNI has no cancellation method:
    // drain an in-flight native writer before reusing its directory, but never commit a
    // cancelled validation. Queued callers remain cancellable, as does lock acquisition.
    private suspend fun validate(context: Context, draft: Pending, callback: IFetchObserver?): SubscriptionMeta? = try {
        context.ensureBundledGeo()
        var cb = callback
        var metadata: SubscriptionMeta? = null
        var primaryMetadataSeen = false
        // Keep the original owner across the staging lock's drain boundary.
        val caller = if (BuildConfig.PURE_RUST) currentCoroutineContext()[kotlinx.coroutines.Job] else null
        withContext(NonCancellable) {
            Clash.fetchAndValid(context.processingDir, draft.source, draft.type != Profile.Type.File, caller) {
                if (it.action == FetchStatus.Action.SubscriptionMetadata) {
                    // The native event contains normalized numbers only and is
                    // emitted after the primary GET and full configuration validation.
                    primaryMetadataSeen = true
                    if (it.args.size == 2) {
                        metadata = SubscriptionMeta.parse(it.args[0], it.args[1]).takeIf { meta -> meta.hasValues }
                    }
                } else {
                    try {
                        cb?.updateStatus(it)
                    } catch (_: Exception) {
                        cb = null
                    }
                }
            }.await()
            caller?.ensureActive()
            if (Clash.isRust) Clash.validateRustProfile(context.processingDir) { captureColdImportSystemDns(context) }
        }
        currentCoroutineContext().ensureActive()
        if (draft.type == Profile.Type.Url) {
            selectSubscriptionMetadata(primaryMetadataSeen, metadata) { fetchSubscriptionMetaHead(context, draft.source) }
        } else null
    } catch (cancelled: kotlinx.coroutines.CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        D.record(D.Source.PROFILE, D.Event.PROFILE_FAILED, D.Level.WARNING)
        throw error
    } catch (error: LinkageError) {
        if (!Clash.isRust) throw error
        D.record(D.Source.PROFILE, D.Event.PROFILE_FAILED, D.Level.WARNING)
        throw IllegalStateException("subscription:rust:core")
    }

    private suspend fun install(context: Context, draft: Pending, old: Imported?, meta: SubscriptionMeta?,
                                removeDraft: Boolean, accountGeneration: String? = null) {
        currentCoroutineContext().ensureActive()
        // Once the first rename happens, finish the paired database/filesystem transaction.
        withContext(NonCancellable) {
            val installed = draft.toInstalled(old, meta)
            suspend fun replace() {
                ProfileStorage.replace(context.processingDir, context.importedDir.resolve(draft.uuid.toString())) {
                    Database.database.withTransaction {
                        if (old == null) ImportedDao().insert(installed) else ImportedDao().update(installed)
                        if (removeDraft) PendingDao().remove(draft.uuid)
                    }
                }
            }
            if (accountGeneration == null) replace() else
                check(AccountImportFence.commitIfCurrent(context.filesDir, accountGeneration, draft.source) {
                    replace()
                }) { "Account changed" }
            if (removeDraft) context.pendingDir.resolve(draft.uuid.toString()).deleteRecursively()
            context.sendProfileChanged(draft.uuid)
            D.record(D.Source.PROFILE, if (old == null) D.Event.PROFILE_IMPORT else D.Event.PROFILE_UPDATE)
        }
    }

    suspend fun apply(context: Context, uuid: UUID, callback: IFetchObserver? = null) = withContext(Dispatchers.IO) {
        processLock.withLock {
            val (draft, old) = edit {
                val pending = PendingDao().queryByUUID(uuid) ?: error("subscription:changed")
                pending.enforceFieldValid()
                val previous = ImportedDao().queryByUUID(uuid)
                ProfileStorage.requireSettled(context.importedDir.resolve(uuid.toString()))
                val newUrl = pending.type == Profile.Type.Url && previous != null && previous.source != pending.source
                ProfileStorage.stage(
                    context.processingDir,
                    if (newUrl) null else context.pendingDir.resolve(uuid.toString()),
                    replacePrimary = pending.type != Profile.Type.File,
                    previousPrimary = previous?.takeIf { it.type == pending.type && it.source == pending.source }
                        ?.let { context.importedDir.resolve(uuid.toString()).resolve("config.yaml") },
                )
                pending to previous
            }
            val meta = validate(context, draft, callback)
            edit {
                check(PendingDao().queryByUUID(uuid) == draft && ImportedDao().queryByUUID(uuid) == old) {
                    "subscription:changed"
                }
                install(context, draft, old, meta, true)
            }
        }
    }

    // Automated imports/refreshes prepare their own validated staging copy. They never patch,
    // consume, or "clean up" a draft owned by a person editing the same subscription.
    suspend fun installUrl(context: Context, id: UUID?, expectedSource: String, name: String, source: String,
                           interval: Long, callback: IFetchObserver? = null,
                           accountGeneration: String? = null): UUID = withContext(Dispatchers.IO) {
        processLock.withLock {
            if (accountGeneration != null)
                check(AccountImportFence.matches(context.filesDir, accountGeneration, source)) { "Account changed" }
            val uuid = id ?: UUID.randomUUID()
            suspend fun requireUniqueSource() {
                if (id != null) return
                check(!ImportedDao().existsSource(Profile.Type.Url, source)) { "subscription:changed" }
                check(!PendingDao().existsSource(Profile.Type.Url, source)) { "subscription:draft" }
            }
            val (draft, old) = edit {
                requireUniqueSource()
                val previous = ImportedDao().queryByUUID(uuid)
                check((id == null && previous == null) ||
                        (id != null && previous?.type == Profile.Type.Url && previous.source == expectedSource)) {
                    "subscription:changed"
                }
                check(!PendingDao().exists(uuid)) { "subscription:draft" }
                ProfileStorage.requireSettled(context.importedDir.resolve(uuid.toString()))
                val pending = Pending(uuid, previous?.name ?: name, Profile.Type.Url, source,
                    previous?.interval ?: interval, 0, 0, 0, 0)
                pending.enforceFieldValid()
                // A different subscription source must not inherit another source's provider files.
                ProfileStorage.stage(
                    context.processingDir,
                    previous?.takeIf { it.source == source }?.let { context.importedDir.resolve(uuid.toString()) },
                    replacePrimary = true,
                    previousPrimary = previous?.takeIf { it.type == Profile.Type.Url && it.source == source }
                        ?.let { context.importedDir.resolve(uuid.toString()).resolve("config.yaml") },
                )
                pending to previous
            }
            val meta = validate(context, draft, callback)
            edit {
                requireUniqueSource()
                check(!PendingDao().exists(uuid)) { "subscription:draft" }
                check(ImportedDao().queryByUUID(uuid) == old) { "subscription:changed" }
                install(context, draft, old, meta, false, accountGeneration)
            }
            uuid
        }
    }

    suspend fun update(context: Context, uuid: UUID, callback: IFetchObserver?) = withContext(Dispatchers.IO) {
        processLock.withLock {
            val old = edit {
                val current = ImportedDao().queryByUUID(uuid) ?: error("subscription:changed")
                check(current.type != Profile.Type.File) { "subscription:invalid" }
                val installed = context.importedDir.resolve(uuid.toString())
                ProfileStorage.requireSettled(installed)
                ProfileStorage.stage(context.processingDir, installed, replacePrimary = true,
                    previousPrimary = installed.resolve("config.yaml"))
                current
            }
            val draft = Pending(uuid, old.name, old.type, old.source, old.interval, 0, 0, 0, 0)
            val meta = validate(context, draft, callback)
            edit {
                check(ImportedDao().queryByUUID(uuid) == old) { "subscription:changed" }
                install(context, draft, old, meta, false)
            }
        }
    }

    // Compatibility for providers exposing metadata only to HEAD. Never send
    // a second GET: that would download the subscription again on weak networks.
    private suspend fun fetchSubscriptionMetaHead(context: Context, url: String): SubscriptionMeta? {
        if (!url.startsWith("https://", true)) return null
        val request = try {
            val versionName = context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "unknown"
            Request.Builder().url(url)
                .header("User-Agent", "ClashMetaForAndroid/$versionName")
                .head().build()
        } catch (_: Exception) { return null }
        return suspendCancellableCoroutine { continuation ->
            val call = httpClient.newCall(request)
            continuation.invokeOnCancellation { call.cancel() }
            call.enqueue(object : Callback {
                override fun onFailure(call: Call, e: IOException) {
                    if (continuation.isActive) continuation.resume(null)
                }
                override fun onResponse(call: Call, response: Response) {
                    val meta = response.use {
                        if (!it.isSuccessful) null else SubscriptionMeta.parseHeaders(
                            it.headers.values("subscription-userinfo"),
                            it.headers.values("profile-update-interval")
                        ).takeIf { result -> result.hasValues }
                    }
                    if (continuation.isActive) continuation.resume(meta)
                }
            })
        }
    }

    suspend fun delete(context: Context, uuid: UUID) {
        withContext(NonCancellable) {
            profileLock.withLock {
                Database.database.withTransaction {
                    ImportedDao().remove(uuid)
                    PendingDao().remove(uuid)
                }
                ServiceStore(context).let { if (it.activeProfile == uuid) it.activeProfile = null }

                val pending = context.pendingDir.resolve(uuid.toString())
                val imported = context.importedDir.resolve(uuid.toString())

                pending.deleteRecursively()
                imported.deleteRecursively()
                com.github.kr328.clash.service.route.LocalPurposeRoutes.delete(context, uuid)
                // Best effort exact-profile ID cleanup of both private history
                // engine stores; never roll back the successfully removed profile.
                if (!com.github.kr328.clash.service.traffic.AndroidTrafficHistoryService.deleteRemovedProfile(context, uuid))
                    com.github.kr328.clash.common.log.Log.w("Traffic history cleanup unavailable")

                context.sendProfileChanged(uuid)
                D.record(D.Source.PROFILE, D.Event.PROFILE_DELETE)
            }
        }
    }

    suspend fun release(context: Context, uuid: UUID): Boolean {
        return withContext(NonCancellable) {
            profileLock.withLock {
                PendingDao().remove(uuid)

                context.pendingDir.resolve(uuid.toString()).deleteRecursively()
            }
        }
    }

    suspend fun activeIfCurrent(context: Context, uuid: UUID, expected: UUID?,
                                accountGeneration: String? = null): Boolean = edit {
        val store = ServiceStore(context)
        val effective = store.activeProfile?.takeIf { ImportedDao().exists(it) }
        if (effective != expected || !ImportedDao().exists(uuid)) return@edit false
        if (accountGeneration != null) {
            val actual = ImportedDao().queryByUUID(uuid) ?: return@edit false
            if (actual.type != Profile.Type.Url || PendingDao().exists(uuid)) return@edit false
            if (!AccountImportFence.activateIfCurrent(context.filesDir, accountGeneration, actual.source) {
                    if (expected != uuid) store.activeProfile = uuid
                }) return@edit false
        } else if (expected != uuid) store.activeProfile = uuid
        if (expected != uuid) {
            context.sendProfileChanged(uuid)
            D.record(D.Source.PROFILE, D.Event.PROFILE_ACTIVATED)
        }
        true
    }

    suspend fun active(context: Context, uuid: UUID) {
        withContext(NonCancellable) {
            profileLock.withLock {
                if (ImportedDao().exists(uuid)) {
                    val store = ServiceStore(context)

                    store.activeProfile = uuid

                    context.sendProfileChanged(uuid)
                    D.record(D.Source.PROFILE, D.Event.PROFILE_ACTIVATED)
                }
            }
        }
    }

    private fun Pending.enforceFieldValid() {
        val scheme = Uri.parse(source)?.scheme?.lowercase()

        when {
            name.isBlank() ->
                throw IllegalArgumentException("Empty name")

            source.isEmpty() && type != Profile.Type.File ->
                throw IllegalArgumentException("Invalid url")

            type == Profile.Type.Url && (scheme != "https" || Uri.parse(source).userInfo != null || Uri.parse(source).host.isNullOrBlank()) ->
                throw IllegalArgumentException("subscription:https")

            source.isNotEmpty() && scheme != "https" && scheme != "content" ->
                throw IllegalArgumentException("Unsupported subscription URL scheme")

            interval != 0L && TimeUnit.MILLISECONDS.toMinutes(interval) < 15 ->
                throw IllegalArgumentException("Invalid interval")
        }
    }
}