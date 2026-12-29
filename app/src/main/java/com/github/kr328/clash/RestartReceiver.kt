package com.github.kr328.clash

import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.UserManager
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.service.StatusProvider
import com.github.kr328.clash.service.hasBootEligibleProfile
import com.github.kr328.clash.util.startClashService
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** The receiver shares :background with the VPN service/status owner. It never
 * prompts for consent, selects another profile or schedules retry alarms. */
class RestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val supported = intent.action == Intent.ACTION_BOOT_COMPLETED ||
            intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (!supported) return
        val app = context.applicationContext

        fun eligible(): Boolean {
            // Never access credential-encrypted settings before the user unlocks.
            if (Build.VERSION.SDK_INT >= 24 &&
                app.getSystemService(UserManager::class.java)?.isUserUnlocked != true) return false
            val explicitlyEnabled = app.packageManager.getComponentEnabledSetting(
                ComponentName(app, RestartReceiver::class.java)
            ) == PackageManager.COMPONENT_ENABLED_STATE_ENABLED
            return explicitlyEnabled && StatusProvider.shouldStartClashOnBoot && !StatusProvider.hasServiceOwner
        }

        val pending = goAsync()
        Global.launch {
            try {
                withTimeoutOrNull(4_000L) {
                    restore.tryRestore(supported, ::eligible, { hasBootEligibleProfile(app) }) {
                        // Recheck on the service's main thread immediately before
                        // dispatch. startClashService requests Android consent first;
                        // a non-null Intent means stop here, never launch that UI.
                        withContext(Dispatchers.Main) {
                            eligible() && app.startClashService() == null
                        }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                // Android/OEM background restrictions or storage/consent failures
                // are ordinary restore failures. No retries or hidden foreground UI.
                Log.w("Boot VPN restore unavailable; manual connection required")
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        private val restore = BootRestoreGate()
    }
}
