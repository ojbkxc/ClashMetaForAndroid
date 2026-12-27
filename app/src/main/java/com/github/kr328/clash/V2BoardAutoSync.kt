package com.github.kr328.clash

import android.content.Context
import com.github.kr328.clash.design.R
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.withProfile
import com.github.kr328.clash.v2board.ConfigManager
import com.github.kr328.clash.v2board.SyncLog
import com.github.kr328.clash.v2board.V2BoardSync
import com.github.kr328.clash.v2board.SessionIdentity
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import com.github.kr328.clash.service.SubscriptionFailure
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.util.concurrent.TimeUnit

object V2BoardAutoSync {
    private val lock = Mutex()

    suspend fun sync(context: Context, subscribeUrl: String, identity: SessionIdentity): Result<String> =
        withContext(Dispatchers.IO) {
            lock.withLock {
                try {
                    val session = V2BoardSync.getInstance(context).session
                    fun checkAccount() = check(session.isCurrent(identity)) { "Account changed" }
                    checkAccount()
                    require(CustomSubscriptionDialog.isValidSubscriptionUrl(subscribeUrl)) { "subscription:https" }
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
                            "subscription:draft"
                        }
                        val base = session.email.ifBlank { ConfigManager.getAppName() }
                        val name = existing?.name?.takeIf { it.isNotBlank() }
                            ?: SubscriptionPolicy.availableName(base, profiles.map { it.name }.toSet())
                        checkAccount()
                        val previousActive = queryActive()?.uuid
                        suspend fun install() = installUrl(existing?.uuid, existing?.source.orEmpty(),
                            name, subscribeUrl, existing?.interval ?: interval)
                        val uuid = try { install() } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (failure: Exception) {
                            if (!SubscriptionFailure.from(failure).transient) throw failure
                            SyncLog.add("订阅服务暂不可用，稍后重试")
                            delay(1000L)
                            checkAccount()
                            install()
                        }
                        currentCoroutineContext().ensureActive()
                        checkAccount()
                        check(session.bindProfile(identity, uuid.toString())) { "Account changed" }
                        // Do not undo a manual switch made while this download was in flight.
                        setActiveIfCurrent(uuid, previousActive)
                        SyncLog.add("订阅已更新")
                        Result.success(if (existing == null) context.getString(R.string.v2board_subscription_added, name)
                            else context.getString(R.string.v2board_subscription_updated))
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
