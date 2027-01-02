package com.github.kr328.clash.service.clash.module

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.app.Service
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.common.log.ProfileLoadStage as PS
import com.github.kr328.clash.common.log.ProfileLoadFailure
import com.github.kr328.clash.common.log.ProfileFailureReason
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.rust.RustControl
import com.github.kr328.clash.core.rust.RustControlException
import com.github.kr328.clash.core.rust.RustSelectorRestoreResult
import com.github.kr328.clash.service.ensureBundledGeo
import com.github.kr328.clash.service.StatusProvider
import com.github.kr328.clash.service.ProfileProcessor
import com.github.kr328.clash.service.RustVpnStartIssue
import com.github.kr328.clash.service.route.LocalPurposeRoutes
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.data.SelectionDao
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.sendClashStarted
import com.github.kr328.clash.service.util.sendProfileLoaded
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.selects.select
import java.util.*

class ConfigurationModule(
    service: Service,
    private val attachRust: (() -> Unit)? = null,
    private val detachRust: (() -> Unit)? = null,
) : Module<ConfigurationModule.LoadException>(service) {
    class LoadException(
        val message: String,
        private val attempted: UUID?,
        private val identityKnown: Boolean,
    ) {
        internal val stopDecision = CompletableDeferred<Boolean>()

        // A failure before reading the selected profile is not safely
        // attributable to a stale request. Fail closed in that case.
        internal fun resolve(current: UUID?, onStop: () -> Unit): Boolean {
            val stop = !identityKnown || attempted == current
            if (stop) onStop()
            stopDecision.complete(stop)
            return stop
        }
    }

    /** Runtime acknowledgement: a newer profile activation queued behind the
     * failed load must win before withdrawing the running VPN. */
    internal suspend fun stopAfterFailure(error: LoadException): Boolean = ProfileProcessor.edit {
        error.resolve(store.activeProfile) { StatusProvider.quiesce(service) }
    }

    private val store = ServiceStore(service)
    private val reload = Channel<Unit>(Channel.CONFLATED)

    override suspend fun run() {
        val broadcasts = receiveBroadcast {
            addAction(Intents.ACTION_PROFILE_CHANGED)
            addAction(Intents.ACTION_OVERRIDE_CHANGED)
        }

        var loaded: UUID? = null
        LocalPurposeRoutes.invalidate()

        reload.trySend(Unit)

        while (true) {
            val changed: UUID? = select {
                broadcasts.onReceive {
                    if (it.action == Intents.ACTION_PROFILE_CHANGED)
                        it.getStringExtra(Intents.EXTRA_UUID)?.let { raw ->
                            runCatching { UUID.fromString(raw) }.getOrNull()
                        }
                    else
                        null
                }
                reload.onReceive {
                    null
                }
            }

            var attempted: UUID? = null
            var identityKnown = false
            var stage = PS.ACTIVE_LOOKUP
            try {
                attempted = store.activeProfile
                identityKnown = true
                val current = attempted ?: throw NullPointerException(
                    if (Clash.isRust) RustVpnStartIssue.PROFILE_MISSING else "No profile selected")

                if (current == loaded && changed != null && changed != loaded)
                    continue

                stage = PS.PROFILE_EDIT_RECHECK
                val active = ProfileProcessor.edit {
                    val requested = store.activeProfile
                    if (requested != current) return@edit null
                    stage = PS.IMPORTED_LOOKUP
                    val profile = ImportedDao().queryByUUID(current)
                        ?: throw NullPointerException(
                            if (Clash.isRust) RustVpnStartIssue.PROFILE_MISSING else "No profile selected")
                    stage = PS.BUNDLED_GEO
                    service.ensureBundledGeo()
                    if (Clash.isRust) {
                        stage = PS.RUST_RELOAD_STOP
                        checkNotNull(attachRust) { "Rust 版需要使用 VPN 模式" }
                        if (loaded != null) {
                            val detach = detachRust
                            if (detach != null) {
                                LocalPurposeRoutes.invalidate()
                                loaded = null
                                StatusProvider.profileInvalidated(service)
                                detach.invoke()
                            } else {
                                check(loaded == null) { RustVpnStartIssue.PROFILE_RELOAD }
                            }
                        }
                    }
                    stage = PS.POLICY_SOURCE_READ
                    LocalPurposeRoutes.load(service, profile) { stage = it }

                    // Restore saved selections while still owning the same edit
                    // lock as manual patches. A new accepted tap cannot be
                    // overwritten by a late restoration or stale-row cleanup.
                    stage = PS.SELECTION_READ
                    val selections = SelectionDao().querySelections(profile.uuid)
                    stage = PS.SELECTION_RESTORE
                    var stale = 0
                    if (Clash.isRust) {
                        for (selection in selections) {
                            val result = try {
                                RustControl.restoreSelector(selection.proxy, selection.selected)
                            } catch (e: RustControlException) {
                                throw IllegalStateException(RustVpnStartIssue.PROFILE_SELECTION, e)
                            }
                            when (result) {
                                RustSelectorRestoreResult.Restored -> Unit
                                // Keep the shared Go row: a valid Go choice may
                                // be absent only from this Rust runtime.
                                RustSelectorRestoreResult.Stale -> stale++
                                RustSelectorRestoreResult.Unverified -> error(RustVpnStartIssue.PROFILE_SELECTION)
                            }
                        }
                    } else {
                        val remove = selections.filterNot { Clash.patchSelector(it.proxy, it.selected) }.map { it.proxy }
                        if (remove.isNotEmpty()) SelectionDao().removeSelections(profile.uuid, remove)
                    }

                    if (Clash.isRust) {
                        stage = PS.RUST_TUN_ATTACH
                        attachRust!!.invoke()
                        stage = PS.RUST_PURPOSE_READBACK
                        LocalPurposeRoutes.assertRustAttached(service, current)
                        if (stale > 0) D.record(D.Source.PROFILE, D.Event.PROFILE_SELECTION_STALE, D.Level.WARNING,
                            detail = stale.coerceAtMost(999))
                    }

                    stage = PS.READY_ACK
                    StatusProvider.profileLoaded(service, profile.name) { first ->
                        if (first) {
                            service.sendClashStarted()
                            D.record(D.Source.PROXY, D.Event.SERVICE_READY)
                        }
                        service.sendProfileLoaded(current)
                    }
                    profile
                }
                stage = PS.POST_LOAD_ACK
                // Only remember an identity the core actually loaded.
                if (active != null) loaded = current
                if (active == null || store.activeProfile != current) {
                    reload.trySend(Unit)
                    continue
                }

                // A current-profile broadcast may already have satisfied the
                // queued internal recovery request; do not reload it again.
                reload.tryReceive()
                Log.d("Profile ${active.name} loaded")
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                LocalPurposeRoutes.invalidate()
                loaded = null
                // Native failures can occur after applying a partial config;
                // do not claim the old profile is still ready during recovery.
                StatusProvider.profileInvalidated(service)
                // A newer profile must not carry packets with the previous Rust
                // rules while the coordinator decides whether to reconnect.
                var cleanupConfirmed = true
                if (Clash.isRust) {
                    try { Clash.stopTun() }
                    catch (cancelled: CancellationException) { throw cancelled }
                    catch (_: LinkageError) { cleanupConfirmed = false }
                    catch (_: Exception) { cleanupConfirmed = false }
                    if (!cleanupConfirmed) {
                        e.addSuppressed(IllegalStateException("vpn:rust:runtime"))
                        try { D.record(D.Source.TUN, D.Event.SERVICE_FAILED, D.Level.ERROR) }
                        catch (_: LinkageError) { } catch (_: Exception) { }
                    }
                }
                D.recordServiceException(D.Source.PROFILE, e, ProfileLoadFailure(stage,
                    ProfileFailureReason.fromReason(e.message)))
                val subscriptionFailure = com.github.kr328.clash.service.SubscriptionFailure.from(e)
                // Preserve finite typed Rust admission reasons until the UI
                // localizes them; never pass unknown native exception text.
                val message = if (Clash.isRust) RustVpnStartIssue.configurationReason(e.message)
                else if (subscriptionFailure.rustCompatibility ||
                    subscriptionFailure == com.github.kr328.clash.service.SubscriptionFailure.StorageRecovery)
                    com.github.kr328.clash.service.SubscriptionFailure.message(service, e)
                else e.message ?: "Unknown"
                val failure = LoadException(message, attempted, identityKnown && cleanupConfirmed)
                enqueueEvent(failure)
                if (failure.stopDecision.await()) return
                // No automatic selection/fallback. Re-read the latest user
                // choice and apply it normally under ProfileProcessor.edit.
                D.record(D.Source.PROFILE, D.Event.PROFILE_LOAD_SUPERSEDED)
                reload.trySend(Unit)
            }
        }
    }
}