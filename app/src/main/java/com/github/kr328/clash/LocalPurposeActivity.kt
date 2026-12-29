package com.github.kr328.clash

import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.design.LocalPurposeDesign
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.util.parseLocalPurposeRoutes
import com.github.kr328.clash.util.withClash
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** Dedicated service/website routes editor, entered only from confirmed rule mode.
 * A persisted edit and a loaded supplement are separate receipts. */
class LocalPurposeActivity : BaseActivity<LocalPurposeDesign>() {
    override suspend fun main() {
        val page = LocalPurposeDesign(this)
        setContentDesign(page)

        suspend fun read(timeoutMillis: Long): LocalPurposeRoutes? {
            val result = withTimeoutOrNull(timeoutMillis) {
                withClash {
                    val mode = queryTunnelState().mode
                    if (mode != TunnelState.Mode.Rule) mode to null
                    else mode to parseLocalPurposeRoutes(queryLocalPurposeRoutes())
                }
            }
            if (result != null && result.first != TunnelState.Mode.Rule) finish()
            return result?.second
        }

        suspend fun refresh() {
            try {
                val result = read(5000L)
                if (isFinishing || isDestroyed) return
                if (result != null) page.update(result) else page.showFailure()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                if (!isFinishing && !isDestroyed) page.showFailure()
            }
        }

        suspend fun save(outgoing: LocalPurposeDesign.Request.Save) {
            if (!activityStarted || isFinishing || isDestroyed ||
                !outgoing.snapshot.canChange(outgoing.purpose, outgoing.group)) {
                page.showFailure()
                return
            }
            // Pin the write to a single remote. A lost Binder result is an
            // unknown outcome, not permission to replay the write.
            val patched: LocalPurposeRoutes? = try {
                withTimeoutOrNull(8000L) {
                    withContext(Dispatchers.IO) {
                        val remote = Remote.service.remote.get()
                        check(Remote.service.remote.isCurrent(remote))
                        val manager = remote.clash()
                        if (manager.queryTunnelState().mode != TunnelState.Mode.Rule) return@withContext null
                        parseLocalPurposeRoutes(manager.patchLocalPurposeRoute(
                            outgoing.snapshot.profileId, outgoing.snapshot.revision,
                            outgoing.snapshot.generation, outgoing.purpose, outgoing.group))
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) { null }
            if (isFinishing || isDestroyed) return

            // Query only if reply is lost. Exact identity and full maps are
            // required, rather than assuming the requested target was saved.
            val observed = if (patched == null) try {
                read(3500L)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) { null } else patched
            if (isFinishing || isDestroyed) return
            if (observed == null) {
                page.showFailure()
                return
            }
            if (observed.status in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict,
                    LocalPurposeStatus.Unavailable)) {
                page.update(observed)
                return
            }
            if (observed.status == LocalPurposeStatus.Invalid &&
                observed.sameRevision(outgoing.snapshot) && observed.routes == outgoing.snapshot.routes &&
                observed.customRoutes == outgoing.snapshot.customRoutes &&
                outgoing.group.isNotEmpty() && outgoing.snapshot.group(outgoing.purpose) == outgoing.group) {
                page.update(observed)
                return
            }
            if (!observed.acknowledges(outgoing.snapshot, outgoing.purpose, outgoing.group)) {
                if (patched == null && observed.sameRevision(outgoing.snapshot))
                    page.showFailure()
                else page.update(observed.copy(status = LocalPurposeStatus.Conflict))
                return
            }
            page.update(observed)
            if (observed.status == LocalPurposeStatus.Pending) launch {
                delay(900)
                if (!isFinishing && !isDestroyed)
                    page.requests.trySend(LocalPurposeDesign.Request.Refresh)
            }
        }

        refresh()
        while (isActive && !isFinishing) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStart, Event.ProfileChanged, Event.ProfileLoaded,
                        Event.ServiceRecreated, Event.ClashStart, Event.ClashStop -> refresh()
                        else -> Unit
                    }
                }
                page.requests.onReceive {
                    when (it) {
                        LocalPurposeDesign.Request.Refresh -> refresh()
                        is LocalPurposeDesign.Request.Save -> save(it)
                    }
                }
            }
        }
    }
}
