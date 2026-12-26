package com.github.kr328.clash

import android.content.Context
import com.github.kr328.clash.design.R
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.withProfile
import com.github.kr328.clash.v2board.ConfigManager
import com.github.kr328.clash.v2board.SyncLog
import com.github.kr328.clash.v2board.V2BoardSync
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.util.concurrent.TimeUnit

object V2BoardAutoSync {
    private val lock = Mutex()

    suspend fun sync(context: Context, subscribeUrl: String, auth: String): Result<String> =
        withContext(Dispatchers.IO) {
            lock.withLock {
                try {
                    val session = V2BoardSync.getInstance(context).session
                    fun checkAccount() = check(auth.isNotBlank() && session.authData == auth) { "Account changed" }
                    checkAccount()
                    require(CustomSubscriptionDialog.isValidSubscriptionUrl(subscribeUrl)) { "Invalid subscription URL" }
                    val interval = TimeUnit.MINUTES.toMillis(ConfigManager.getSyncIntervalMinutes())
                    SyncLog.add("正在同步订阅")
                    withProfile {
                        checkAccount()
                        val profiles = queryAll().filter { it.type == Profile.Type.Url }
                        val existing = SubscriptionPolicy.matchProfile(
                            profiles, session.v2boardProfileUuid, subscribeUrl,
                            { it.uuid.toString() }, { it.source }, { it.pending }
                        )
                        check(existing?.pending != true) {
                            context.getString(R.string.profile_review_draft)
                        }
                        val base = session.email.ifBlank { ConfigManager.getAppName() }
                        val name = existing?.name?.takeIf { it.isNotBlank() }
                            ?: SubscriptionPolicy.availableName(base, profiles.map { it.name }.toSet())
                        checkAccount()
                        val uuid = existing?.uuid ?: create(Profile.Type.Url, name, subscribeUrl)
                        var committed = false
                        try {
                            // patch writes a pending profile. update(uuid) would schedule the OLD source.
                            patch(uuid, name, subscribeUrl, interval)
                            for (attempt in 1..2) {
                                currentCoroutineContext().ensureActive()
                                checkAccount()
                                try {
                                    commit(uuid)
                                    committed = true
                                    break
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (failure: Exception) {
                                    if (attempt == 2) throw failure
                                    SyncLog.add("订阅下载失败，稍后重试")
                                    delay(1000L)
                                }
                            }
                            val updated = queryByUUID(uuid)
                            check(updated != null && updated.imported && !updated.pending && updated.source == subscribeUrl) {
                                "订阅已更改，请重新同步"
                            }
                            checkAccount()
                            check(session.bindProfile(auth, uuid.toString()))
                            if (!updated.active) setActive(updated)
                            SyncLog.add("订阅已更新并激活")
                            Result.success(
                                if (existing == null) context.getString(R.string.v2board_subscription_added, name)
                                else context.getString(R.string.v2board_subscription_updated)
                            )
                        } finally {
                            // Discard only the failed draft created here. Keep installed profiles and user edits.
                            if (!committed && existing?.pending != true) {
                                withContext(NonCancellable) {
                                    runCatching {
                                        val draft = queryByUUID(uuid)
                                        if (draft?.pending == true && draft.source == subscribeUrl && draft.name == name) {
                                            release(uuid)
                                        }
                                    }
                                }
                            }
                        }
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (error: Exception) {
                    SyncLog.add("订阅同步失败 (${error.javaClass.simpleName})")
                    Result.failure(error)
                }
            }
        }
}
