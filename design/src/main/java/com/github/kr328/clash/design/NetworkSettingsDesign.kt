package com.github.kr328.clash.design

import android.content.Context
import android.os.Build
import android.view.View
import com.github.kr328.clash.common.compat.getDrawableCompat
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.model.AppScopeLabels
import com.github.kr328.clash.design.model.NetworkSettingsAvailability
import com.github.kr328.clash.design.preference.*
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root
import com.github.kr328.clash.service.model.AccessControlMode
import com.github.kr328.clash.service.store.ServiceStore

class NetworkSettingsDesign(
    context: Context,
    srvStore: ServiceStore,
    running: Boolean,
    tunIpv6: Boolean? = null,
    rust: Boolean = false,
    savedAppMode: AccessControlMode? = srvStore.accessControlMode,
) : Design<NetworkSettingsDesign.Request>(context) {
    enum class Request {
        StartAccessControlList,
        RepairNetwork,
    }

    private val binding = DesignSettingsCommonBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    private lateinit var appScope: ClickablePreference

    fun showAppScope(mode: AccessControlMode?) {
        appScope.summary = mode?.let { context.getText(AppScopeLabels.title(it)) }
    }

    init {
        binding.surface = surface

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)

        val screen = groupedSettingsPage(context) {
            val vpnDependencies: MutableList<Preference> = mutableListOf()
            fun applyAvailability() {
                val availability = NetworkSettingsAvailability(
                    running,
                    filtersApps = savedAppMode != null && savedAppMode != AccessControlMode.AcceptAll,
                )
                vpnDependencies.forEach { it.enabled = availability.tunOptionsEditable }
            }

            if (running) tips(R.string.settings_simple_network_locked)

            if (rust && srvStore.needsRustNetworkRepair) {
                section(R.string.rust_network_conflict)
                clickable(title = R.string.rust_network_repair, summary = R.string.rust_network_changes) {
                    icon = context.getDrawableCompat(R.drawable.ic_settings_shield_line)
                    clicked { requests.trySend(Request.RepairNetwork) }
                    enabled = !running
                }
            }

            section(R.string.settings_connection_section)
            appScope = clickable(title = R.string.app_vpn_scope_title) {
                icon = context.getDrawableCompat(R.drawable.ic_baseline_apps)
                clicked { requests.trySend(Request.StartAccessControlList) }
            }
            showAppScope(savedAppMode)

            switch(
                value = srvStore::allowIpv6,
                icon = R.drawable.ic_settings_globe_line,
                title = R.string.allow_ipv6,
                summary = when {
                    !running -> R.string.settings_ipv6_disconnected_summary
                    tunIpv6 == true -> R.string.settings_ipv6_attached_summary
                    tunIpv6 == false -> R.string.settings_ipv6_disabled_summary
                    else -> R.string.settings_ipv6_unknown_summary
                },
                configure = vpnDependencies::add,
            )

            advanced {
                section(R.string.vpn_service_options)
                switch(
                    value = srvStore::bypassPrivateNetwork,
                    icon = R.drawable.ic_settings_network_line,
                    title = R.string.bypass_private_network,
                    summary = R.string.bypass_private_network_summary,
                    configure = vpnDependencies::add,
                )

                switch(
                    value = srvStore::allowBypass,
                    icon = R.drawable.ic_settings_shield_line,
                    title = R.string.allow_bypass,
                    summary = R.string.allow_bypass_summary,
                    configure = vpnDependencies::add,
                )
                if (!rust) {
                    switch(
                        value = srvStore::dnsHijacking,
                        title = R.string.dns_hijacking,
                        summary = R.string.dns_hijacking_summary,
                        configure = vpnDependencies::add,
                    )

                    if (Build.VERSION.SDK_INT >= 29) {
                        switch(
                            value = srvStore::systemProxy,
                            title = R.string.system_proxy,
                            summary = R.string.system_proxy_summary,
                            configure = vpnDependencies::add,
                        )
                    }

                    selectableList(
                        value = srvStore::tunStackMode,
                        values = arrayOf(
                            "system",
                            "gvisor",
                            "mixed"
                        ),
                        valuesText = arrayOf(
                            R.string.tun_stack_system,
                            R.string.tun_stack_gvisor,
                            R.string.tun_stack_mixed
                        ),
                        title = R.string.settings_simple_tun_stack,
                        configure = vpnDependencies::add,
                    )
                }
            }

            applyAvailability()
        }

        binding.content.addView(screen.root)
    }
}