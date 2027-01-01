package com.github.kr328.clash

import android.view.Window
import android.os.SystemClock
import android.view.WindowManager
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.core.model.ActiveConnectionPageWire
import com.github.kr328.clash.design.ConnectionsDesign
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.service.remote.IClashManager
import com.github.kr328.clash.service.remote.IRemoteService
import kotlinx.coroutines.*
import java.util.UUID

/** Open/refresh is a user-visible read only; no periodic background collection. */
internal class HomeConnectionsController(
    private val scope: CoroutineScope,
    private val window: Window,
    private val page: ConnectionsDesign,
    private val visibleProfile: () -> String?,
) {
    private var ownsSecureFlag = false
    private class Lease(
        val id: String, val profile: String, val remote: IRemoteService, val manager: IClashManager,
        val openedAtMs: Long,
    )
    private var lease: Lease? = null
    private var work: Job? = null
    private var expiry: Job? = null
    private var epoch = 0L
    private val navigation = ConnectionPageNavigation()

    fun handle(action: ConnectionsDesign.Request) {
        if (action == ConnectionsDesign.Request.Close) {
            retire(ActiveConnectionPageWire.Status.UNAVAILABLE)
            if (ownsSecureFlag) window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
            ownsSecureFlag = false
            return
        }
        if (window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE == 0) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            ownsSecureFlag = true
        }
        request(action)
    }

    private fun close(old: Lease?) {
        if (old == null) return
        // Best effort with the already acquired binder only; never bind a service
        // or query native/controller state from a background screen. Service TTL
        // bounds retention if process death prevents this close.
        Global.launch(Dispatchers.IO) {
            try {
                withTimeoutOrNull(750) {
                    if (Remote.service.remote.isCurrent(old.remote)) old.manager.closeActiveConnectionView(old.id)
                }
            } catch (_: Exception) { }
        }
    }

    private fun retire(status: ActiveConnectionPageWire.Status) {
        epoch++
        work?.cancel()
        work = null
        expiry?.cancel()
        expiry = null
        navigation.clear()
        val old = lease
        lease = null
        close(old)
        page.clear(status)
    }

    private fun request(action: ConnectionsDesign.Request) {
        val expected = visibleProfile()
        if (expected == null || lease?.let { it.profile != expected } == true) {
            retire(ActiveConnectionPageWire.Status.UNAVAILABLE)
            return
        }
        if (work?.isActive == true) return
        val existing = lease
        val prior = navigation.current
        val offset = when (action) {
            ConnectionsDesign.Request.Refresh -> 0
            ConnectionsDesign.Request.Next -> navigation.nextOffset() ?: return
            ConnectionsDesign.Request.Previous -> navigation.previousOffset() ?: return
            ConnectionsDesign.Request.Close -> return
        }
        val ticket = ++epoch
        page.loading()
        work = scope.launch {
            var provisional: Lease? = null
            try {
                val result = withTimeoutOrNull(5_000L) {
                    withContext(Dispatchers.IO) {
                        val resource = Remote.service.remote
                        val selected = if (existing != null && resource.isCurrent(existing.remote)) existing else {
                            if (action != ConnectionsDesign.Request.Refresh) return@withContext null
                            val remote = resource.get()
                            val manager = remote.clash()
                            val profile = remote.profile().queryActive()?.uuid?.toString() ?: return@withContext null
                            if (profile != expected || !resource.isCurrent(remote)) return@withContext null
                            val candidate = Lease(UUID.randomUUID().toString(), profile, remote, manager, SystemClock.elapsedRealtime())
                            // Capture before opening so a cancelled/uncertain RPC can
                            // still issue a close to exactly this prospective lease.
                            provisional = candidate
                            if (!manager.openActiveConnectionView(profile, candidate.id)) return@withContext null
                            candidate
                        }
                        val wire = if (action == ConnectionsDesign.Request.Refresh)
                            selected.manager.sampleActiveConnections(selected.profile, selected.id)
                        else {
                            val sample = prior?.sampleId ?: return@withContext null
                            selected.manager.queryActiveConnectionPage(selected.profile, selected.id, sample, offset)
                        }
                        if (!resource.isCurrent(selected.remote)) null else selected to wire
                    }
                }
                if (ticket != epoch) return@launch
                if (visibleProfile() != expected) {
                    retire(ActiveConnectionPageWire.Status.STALE)
                    return@launch
                }
                if (result == null) {
                    retire(ActiveConnectionPageWire.Status.ERROR)
                    return@launch
                }
                val (selected, wire) = result
                if (wire.status != ActiveConnectionPageWire.Status.AVAILABLE) {
                    retire(wire.status)
                    return@launch
                }
                val accepted = if (action == ConnectionsDesign.Request.Refresh)
                    navigation.fresh(wire, selected.id, selected.profile)
                else navigation.move(wire, action == ConnectionsDesign.Request.Next)
                if (!accepted || !Remote.service.remote.isCurrent(selected.remote)) {
                    retire(ActiveConnectionPageWire.Status.STALE)
                    return@launch
                }
                if (existing !== selected) {
                    close(existing)
                    expiry?.cancel()
                    expiry = scope.launch {
                        // Privacy expiry of the local displayed snapshot; no engine read.
                        delay((45_000L - (SystemClock.elapsedRealtime() - selected.openedAtMs)).coerceAtLeast(0L))
                        if (lease === selected) retire(ActiveConnectionPageWire.Status.STALE)
                    }
                }
                lease = selected
                page.show(wire, navigation.hasPrevious, action == ConnectionsDesign.Request.Previous)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                if (ticket == epoch) retire(ActiveConnectionPageWire.Status.ERROR)
            } catch (_: LinkageError) {
                if (ticket == epoch) retire(ActiveConnectionPageWire.Status.UNSUPPORTED)
            } finally {
                // An open that lost its caller can never become the next screen's lease.
                provisional?.takeIf { it !== lease }?.let(::close)
                if (ticket == epoch) work = null
            }
        }
    }
}
