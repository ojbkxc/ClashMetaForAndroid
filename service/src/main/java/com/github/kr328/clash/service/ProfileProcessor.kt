package com.github.kr328.clash.service

import android.content.Context
import android.net.Uri
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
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
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.math.BigDecimal
import java.util.*
import java.util.concurrent.TimeUnit

object ProfileProcessor {
    private val profileLock = Mutex()
    private val processLock = Mutex()
    private val httpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(15, TimeUnit.SECONDS)
            .build()
    }

    private data class SubscriptionMeta(
        val upload: Long,
        val download: Long,
        val total: Long,
        val expire: Long,
        val updateIntervalHours: Long?,
    )

    suspend fun apply(context: Context, uuid: UUID, callback: IFetchObserver? = null) {
        withContext(NonCancellable) {
            processLock.withLock {
                val snapshot = profileLock.withLock {
                    val pending = PendingDao().queryByUUID(uuid)
                        ?: throw IllegalArgumentException("profile $uuid not found")

                    pending.enforceFieldValid()

                    context.processingDir.deleteRecursively()
                    context.processingDir.mkdirs()

                    context.pendingDir.resolve(pending.uuid.toString())
                        .copyRecursively(context.processingDir, overwrite = true)

                    pending
                }

                val force = snapshot.type != Profile.Type.File
                var cb = callback

                Clash.fetchAndValid(context.processingDir, snapshot.source, force) {
                    try {
                        cb?.updateStatus(it)
                    } catch (e: Exception) {
                        cb = null

                        Log.w("Report fetch status: $e", e)
                    }
                }.await()

                val subscriptionMeta = if (snapshot.type == Profile.Type.Url) {
                    withContext(Dispatchers.IO) {
                        fetchSubscriptionMeta(context, snapshot.source)
                    }
                } else null

                profileLock.withLock {
                    if (PendingDao().queryByUUID(snapshot.uuid) == snapshot) {
                        context.importedDir.resolve(snapshot.uuid.toString())
                            .deleteRecursively()
                        context.processingDir
                            .copyRecursively(context.importedDir.resolve(snapshot.uuid.toString()))

                        val old = ImportedDao().queryByUUID(snapshot.uuid)
                        val upload = subscriptionMeta?.upload ?: old?.upload ?: 0L
                        val download = subscriptionMeta?.download ?: old?.download ?: 0L
                        val total = subscriptionMeta?.total ?: old?.total ?: 0L
                        val expire = subscriptionMeta?.expire ?: old?.expire ?: 0L
                        var updateInterval: Long = snapshot.interval

                        if (snapshot.type == Profile.Type.Url &&
                            old == null && snapshot.interval == 0L
                        ) {
                            val intervalHours = subscriptionMeta?.updateIntervalHours
                            if (intervalHours != null) {
                                updateInterval = if (intervalHours > 0) {
                                    TimeUnit.HOURS.toMillis(intervalHours)
                                        .coerceAtLeast(TimeUnit.MINUTES.toMillis(15))
                                } else {
                                    0L
                                }
                            }
                        }

                        if (snapshot.type == Profile.Type.Url || snapshot.type == Profile.Type.File) {
                            val new = Imported(
                                snapshot.uuid,
                                snapshot.name,
                                snapshot.type,
                                snapshot.source,
                                if (snapshot.type == Profile.Type.Url) updateInterval else snapshot.interval,
                                upload,
                                download,
                                total,
                                expire,
                                old?.createdAt ?: System.currentTimeMillis()
                            )
                            if (old != null) {
                                ImportedDao().update(new)
                            } else {
                                ImportedDao().insert(new)
                            }

                            PendingDao().remove(snapshot.uuid)

                            context.pendingDir.resolve(snapshot.uuid.toString())
                                .deleteRecursively()

                            context.sendProfileChanged(snapshot.uuid)
                        }
                    }
                }
            }
        }
    }

    suspend fun update(context: Context, uuid: UUID, callback: IFetchObserver?) {
        withContext(NonCancellable) {
            processLock.withLock {
                val snapshot = profileLock.withLock {
                    val imported = ImportedDao().queryByUUID(uuid)
                        ?: throw IllegalArgumentException("profile $uuid not found")

                    context.processingDir.deleteRecursively()
                    context.processingDir.mkdirs()

                    context.importedDir.resolve(imported.uuid.toString())
                        .copyRecursively(context.processingDir, overwrite = true)

                    imported
                }

                var cb = callback

                Clash.fetchAndValid(context.processingDir, snapshot.source, true) {
                    try {
                        cb?.updateStatus(it)
                    } catch (e: Exception) {
                        cb = null

                        Log.w("Report fetch status: $e", e)
                    }
                }.await()

                val subscriptionMeta = if (snapshot.type == Profile.Type.Url) {
                    withContext(Dispatchers.IO) {
                        fetchSubscriptionMeta(context, snapshot.source)
                    }
                } else null

                profileLock.withLock {
                    val current = ImportedDao().queryByUUID(snapshot.uuid)
                    if (current != null) {
                        context.importedDir.resolve(snapshot.uuid.toString()).deleteRecursively()
                        context.processingDir
                            .copyRecursively(context.importedDir.resolve(snapshot.uuid.toString()))

                        if (subscriptionMeta != null) {
                            ImportedDao().update(
                                current.copy(
                                    upload = subscriptionMeta.upload,
                                    download = subscriptionMeta.download,
                                    total = subscriptionMeta.total,
                                    expire = subscriptionMeta.expire,
                                )
                            )
                        }

                        context.sendProfileChanged(snapshot.uuid)
                    }
                }
            }
        }
    }

    private fun fetchSubscriptionMeta(context: Context, url: String): SubscriptionMeta? {
        if (!url.startsWith("https://", true) && !url.startsWith("http://", true)) {
            return null
        }

        return try {
            val versionName = context.packageManager
                .getPackageInfo(context.packageName, 0).versionName ?: "unknown"
            val userAgent = "ClashMetaForAndroid/$versionName"

            val headReq = Request.Builder()
                .url(url)
                .header("User-Agent", userAgent)
                .head()
                .build()

            var userinfo: String? = null
            var updateIntervalHeader: String? = null
            var gotUsefulHeader = false

            httpClient.newCall(headReq).execute().use { response ->
                if (response.isSuccessful) {
                    userinfo = response.headers["subscription-userinfo"]
                    updateIntervalHeader = response.headers["profile-update-interval"]
                    gotUsefulHeader = userinfo != null || updateIntervalHeader != null
                }
            }

            if (!gotUsefulHeader) {
                val getReq = Request.Builder()
                    .url(url)
                    .header("User-Agent", userAgent)
                    .get()
                    .build()
                httpClient.newCall(getReq).execute().use { response ->
                    if (!response.isSuccessful) return null
                    userinfo = response.headers["subscription-userinfo"]
                    updateIntervalHeader = response.headers["profile-update-interval"]
                }
            }

            if (userinfo == null && updateIntervalHeader == null) return null

            var upload = 0L
            var download = 0L
            var total = 0L
            var expire = 0L

            if (userinfo != null) {
                for (flag in userinfo!!.split(";")) {
                    val info = flag.split("=", limit = 2)
                    if (info.size < 2) continue
                    val key = info[0].trim().lowercase(Locale.ROOT)
                    val value = info[1].trim()
                    if (value.isEmpty()) continue
                    try {
                        when {
                            key.contains("upload") ->
                                upload = BigDecimal(value.substringBefore('.')).longValueExact()
                            key.contains("download") ->
                                download = BigDecimal(value.substringBefore('.')).longValueExact()
                            key.contains("total") ->
                                total = BigDecimal(value.substringBefore('.')).longValueExact()
                            key.contains("expire") ->
                                value.toDoubleOrNull()?.let { expire = (it * 1000).toLong() }
                        }
                    } catch (e: Exception) {
                        Log.w("Parse subscription-userinfo flag failed ($key=$value): ${e.message}")
                    }
                }
            }

            SubscriptionMeta(
                upload = upload,
                download = download,
                total = total,
                expire = expire,
                updateIntervalHours = updateIntervalHeader?.trim()?.toLongOrNull(),
            )
        } catch (e: Exception) {
            Log.w("Fetch subscription metadata failed: ${e.message}")
            null
        }
    }

    suspend fun delete(context: Context, uuid: UUID) {
        withContext(NonCancellable) {
            profileLock.withLock {
                ImportedDao().remove(uuid)
                PendingDao().remove(uuid)

                val pending = context.pendingDir.resolve(uuid.toString())
                val imported = context.importedDir.resolve(uuid.toString())

                pending.deleteRecursively()
                imported.deleteRecursively()

                context.sendProfileChanged(uuid)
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

    suspend fun active(context: Context, uuid: UUID) {
        withContext(NonCancellable) {
            profileLock.withLock {
                if (ImportedDao().exists(uuid)) {
                    val store = ServiceStore(context)

                    store.activeProfile = uuid

                    context.sendProfileChanged(uuid)
                }
            }
        }
    }

    private fun Pending.enforceFieldValid() {
        val scheme = Uri.parse(source)?.scheme?.lowercase(Locale.getDefault())

        when {
            name.isBlank() ->
                throw IllegalArgumentException("Empty name")

            source.isEmpty() && type != Profile.Type.File ->
                throw IllegalArgumentException("Invalid url")

            source.isNotEmpty() && scheme != "https" && scheme != "http" && scheme != "content" ->
                throw IllegalArgumentException("Unsupported url $source")

            interval != 0L && TimeUnit.MILLISECONDS.toMinutes(interval) < 15 ->
                throw IllegalArgumentException("Invalid interval")
        }
    }
}