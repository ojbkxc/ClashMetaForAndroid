package com.github.kr328.clash

import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Bundle
import androidx.appcompat.app.AlertDialog
import androidx.core.content.getSystemService
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.design.SettingsDesign
import com.github.kr328.clash.remote.StatusClient
import com.github.kr328.clash.util.withProfile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import com.github.kr328.clash.design.R as DesignR

class SettingsActivity : BaseActivity<SettingsDesign>() {
    private var restoredAdvanced = false
    private var diagnosticJob: Job? = null
    private var diagnosticDialog: AlertDialog? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        restoredAdvanced = savedInstanceState?.getBoolean(STATE_ADVANCED_EXPANDED) ?: false
        super.onCreate(savedInstanceState)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean(STATE_ADVANCED_EXPANDED, design?.advancedExpanded ?: restoredAdvanced)
        super.onSaveInstanceState(outState)
    }

    override fun onStop() {
        super.onStop()
        diagnosticJob?.cancel()
        diagnosticDialog?.dismiss()
        diagnosticDialog = null
    }

    override suspend fun main() {
        val design = SettingsDesign(this, restoredAdvanced)

        setContentDesign(design)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                }
                design.requests.onReceive {
                    when (it) {
                        SettingsDesign.Request.StartApp ->
                            startActivity(AppSettingsActivity::class.intent)
                        SettingsDesign.Request.CheckUpdate ->
                            launch { UpdateChecker.checkAndPrompt(this@SettingsActivity) }
                        SettingsDesign.Request.DiagnoseConnection -> {
                            if (diagnosticJob?.isActive != true && diagnosticDialog?.isShowing != true) {
                                diagnosticJob = launch { showConnectionDiagnostic() }
                            }
                        }
                        SettingsDesign.Request.OpenHelp ->
                            startActivity(HelpActivity::class.intent)
                        SettingsDesign.Request.ViewSyncLog ->
                            startActivity(SyncLogActivity::class.intent)
                        SettingsDesign.Request.StartNetwork ->
                            startActivity(NetworkSettingsActivity::class.intent)
                        SettingsDesign.Request.StartOverride ->
                            startActivity(OverrideSettingsActivity::class.intent)
                        SettingsDesign.Request.StartMetaFeature ->
                            startActivity(MetaFeatureSettingsActivity::class.intent)
                        SettingsDesign.Request.OpenProviders ->
                            startActivity(ProvidersActivity::class.intent)
                        SettingsDesign.Request.OpenLogs ->
                            startActivity(LogsActivity::class.intent)
                        SettingsDesign.Request.StartRoot ->
                            startActivity(RootSettingsActivity::class.intent)
                    }
                }
            }
        }
    }

    private suspend fun showConnectionDiagnostic() {
        val subscription = withTimeoutOrNull(1500L) {
            try {
                if (withProfile { queryActive() }?.imported == true)
                    ConnectionDiagnostic.Subscription.Ready
                else
                    ConnectionDiagnostic.Subscription.Missing
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                ConnectionDiagnostic.Subscription.Unknown
            }
        } ?: ConnectionDiagnostic.Subscription.Unknown

        val snapshot = withContext(Dispatchers.IO) {
            ConnectionDiagnostic(
                network = readNetworkState(),
                subscription = subscription,
                // Positive only. A null read may mean stopped, starting or unavailable.
                profileLoaded = StatusClient(this@SettingsActivity).currentProfile() != null,
            )
        }
        if (!activityStarted || isFinishing || isDestroyed) return

        val network = when (snapshot.network) {
            ConnectionDiagnostic.Network.Validated -> DesignR.string.diagnostic_network_validated
            ConnectionDiagnostic.Network.Unverified -> DesignR.string.diagnostic_network_unverified
            ConnectionDiagnostic.Network.None -> DesignR.string.diagnostic_network_none
            ConnectionDiagnostic.Network.Unknown -> DesignR.string.diagnostic_unknown
        }
        val profile = when (snapshot.subscription) {
            ConnectionDiagnostic.Subscription.Ready -> DesignR.string.diagnostic_subscription_ready
            ConnectionDiagnostic.Subscription.Missing -> DesignR.string.diagnostic_subscription_missing
            ConnectionDiagnostic.Subscription.Unknown -> DesignR.string.diagnostic_unknown
        }
        val service = if (snapshot.profileLoaded)
            DesignR.string.diagnostic_service_loaded else DesignR.string.diagnostic_service_unconfirmed
        val nextStep = when (snapshot.nextStep()) {
            ConnectionDiagnostic.NextStep.ConnectNetwork -> DesignR.string.diagnostic_next_network
            ConnectionDiagnostic.NextStep.ChooseSubscription -> DesignR.string.diagnostic_next_subscription
            ConnectionDiagnostic.NextStep.VerifyNetwork -> DesignR.string.diagnostic_next_verify
            ConnectionDiagnostic.NextStep.TryConnecting -> DesignR.string.diagnostic_next_connect
            ConnectionDiagnostic.NextStep.TryRoute -> DesignR.string.diagnostic_next_route
            ConnectionDiagnostic.NextStep.Refresh -> DesignR.string.diagnostic_next_refresh
        }

        val dialog = AlertDialog.Builder(this)
            .setTitle(DesignR.string.settings_diagnostic_title)
            .setMessage(getString(
                DesignR.string.diagnostic_snapshot,
                getString(network), getString(profile), getString(service), getString(nextStep),
            ))
            .setNeutralButton(android.R.string.ok, null)
        when (snapshot.nextStep()) {
            ConnectionDiagnostic.NextStep.ChooseSubscription -> dialog.setPositiveButton(
                DesignR.string.diagnostic_open_subscriptions
            ) { _, _ -> startActivity(ProfilesActivity::class.intent) }
            ConnectionDiagnostic.NextStep.TryConnecting,
            ConnectionDiagnostic.NextStep.TryRoute -> dialog.setPositiveButton(
                DesignR.string.diagnostic_return_home
            ) { _, _ -> finish() }
            else -> Unit
        }
        diagnosticDialog = dialog.show()
    }

    @Suppress("DEPRECATION")
    private fun readNetworkState(): ConnectionDiagnostic.Network {
        return try {
            val manager = getSystemService<ConnectivityManager>()
                ?: return ConnectionDiagnostic.Network.Unknown
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                val active = manager.activeNetwork ?: return ConnectionDiagnostic.Network.None
                val capabilities = manager.getNetworkCapabilities(active)
                    ?: return ConnectionDiagnostic.Network.Unknown
                if (capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED))
                    ConnectionDiagnostic.Network.Validated
                else
                    ConnectionDiagnostic.Network.Unverified
            } else if (manager.activeNetworkInfo?.isConnected == true) {
                ConnectionDiagnostic.Network.Unverified
            } else {
                ConnectionDiagnostic.Network.None
            }
        } catch (_: Exception) {
            ConnectionDiagnostic.Network.Unknown
        }
    }

    private companion object {
        const val STATE_ADVANCED_EXPANDED = "settings.advanced_expanded"
    }
}
