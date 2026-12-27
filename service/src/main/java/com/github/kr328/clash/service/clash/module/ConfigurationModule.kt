package com.github.kr328.clash.service.clash.module

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.app.Service
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.service.ensureBundledGeo
import com.github.kr328.clash.service.StatusProvider
import com.github.kr328.clash.service.ProfileProcessor
import com.github.kr328.clash.service.route.LocalPurposeRoutes
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.data.SelectionDao
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.importedDir
import com.github.kr328.clash.service.util.sendClashStarted
import com.github.kr328.clash.service.util.sendProfileLoaded
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.selects.select
import java.util.*

class ConfigurationModule(service: Service) : Module<ConfigurationModule.LoadException>(service) {
    data class LoadException(val message: String)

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

            try {
                val current = store.activeProfile
                    ?: throw NullPointerException("No profile selected")

                if (current == loaded && changed != null && changed != loaded)
                    continue

                loaded = current

                val active = ProfileProcessor.edit {
                    val requested = store.activeProfile
                    if (requested != current) return@edit null
                    val profile = ImportedDao().queryByUUID(current)
                        ?: throw NullPointerException("No profile selected")
                    service.ensureBundledGeo()
                    LocalPurposeRoutes.load(service, profile)

                    // Restore saved selections while still owning the same edit
                    // lock as manual patches. A new accepted tap cannot be
                    // overwritten by a late restoration or stale-row cleanup.
                    val remove = SelectionDao().querySelections(profile.uuid)
                        .filterNot { Clash.patchSelector(it.proxy, it.selected) }
                        .map { it.proxy }
                    if (remove.isNotEmpty()) SelectionDao().removeSelections(profile.uuid, remove)

                    StatusProvider.profileLoaded(service, profile.name) { first ->
                        if (first) {
                            service.sendClashStarted()
                            D.record(D.Source.PROXY, D.Event.SERVICE_READY)
                        }
                        service.sendProfileLoaded(current)
                    }
                    profile
                }
                if (active == null || store.activeProfile != current) {
                    reload.trySend(Unit)
                    continue
                }

                Log.d("Profile ${active.name} loaded")
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                LocalPurposeRoutes.invalidate()
                D.record(D.Source.PROFILE, D.Event.PROFILE_FAILED, D.Level.ERROR)
                return enqueueEvent(LoadException(e.message ?: "Unknown"))
            }
        }
    }
}