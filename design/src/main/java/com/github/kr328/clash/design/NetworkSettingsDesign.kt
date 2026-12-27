package com.github.kr328.clash.design

import android.content.Context
import android.os.Build
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.model.NetworkSettingsAvailability
import com.github.kr328.clash.design.preference.*
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root
import com.github.kr328.clash.service.model.AccessControlMode
import com.github.kr328.clash.service.store.ServiceStore

class NetworkSettingsDesign(
    context: Context,
    uiStore: UiStore,
    srvStore: ServiceStore,
    running: Boolean,
) : Design<NetworkSettingsDesign.Request>(context) {
    enum class Request {
        StartAccessControlList
    }

    private val binding = DesignSettingsCommonBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    init {
        binding.surface = surface

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)

        val screen = groupedSettingsPage(context, R.string.settings_simple_network_intro) {
            val vpnDependencies: MutableList<Preference> = mutableListOf()
            var accessList: ClickablePreference? = null
            fun applyAvailability() {
                val availability = NetworkSettingsAvailability(
                    uiStore.enableVpn, running, srvStore.accessControlMode != AccessControlMode.AcceptAll,
                )
                vpnDependencies.forEach { it.enabled = availability.tunOptionsEditable }
                accessList?.apply {
                    enabled = availability.appListEditable
                    summary = context.getText(when {
                        !availability.tunEnabled -> R.string.settings_simple_tun_gate
                        !availability.filtersApps -> R.string.nested_apps_all
                        availability.appListNeedsRestart -> R.string.settings_simple_apps_restart
                        else -> R.string.access_control_packages_summary
                    })
                }
            }

            section(R.string.nested_device_traffic)
            if (running) {
                tips(R.string.settings_simple_network_locked)
            }
            val vpn = switch(
                value = uiStore::enableVpn,
                icon = R.drawable.ic_baseline_vpn_lock,
                title = R.string.settings_simple_tun_title,
                summary = R.string.nested_vpn_hint
            ) {
                listener = OnChangedListener {
                    applyAvailability()
                }
            }

            advanced {
                section(R.string.vpn_service_options)
                tips(R.string.settings_simple_tun_gate)

                switch(
                    value = srvStore::bypassPrivateNetwork,
                    title = R.string.bypass_private_network,
                    summary = R.string.bypass_private_network_summary,
                    configure = vpnDependencies::add,
                )

                switch(
                    value = srvStore::dnsHijacking,
                    title = R.string.dns_hijacking,
                    summary = R.string.dns_hijacking_summary,
                    configure = vpnDependencies::add,
                )

                switch(
                    value = srvStore::allowBypass,
                    title = R.string.allow_bypass,
                    summary = R.string.allow_bypass_summary,
                    configure = vpnDependencies::add,
                )

                switch(
                    value = srvStore::allowIpv6,
                    title = R.string.allow_ipv6,
                    summary = R.string.allow_ipv6_summary,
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

                section(R.string.nested_app_routing)
                selectableList(
                    value = srvStore::accessControlMode,
                    values = AccessControlMode.values(),
                    valuesText = arrayOf(
                        R.string.allow_all_apps,
                        R.string.allow_selected_apps,
                        R.string.deny_selected_apps
                    ),
                    title = R.string.access_control_mode,
                    configure = {
                        vpnDependencies.add(this)
                        listener = OnChangedListener { applyAvailability() }
                    },
                )

                accessList = clickable(title = R.string.access_control_packages) {
                    clicked {
                        if (uiStore.enableVpn && srvStore.accessControlMode != AccessControlMode.AcceptAll) {
                            requests.trySend(Request.StartAccessControlList)
                        }
                    }
                }
            }

            vpn.enabled = !running
            applyAvailability()
        }

        binding.content.addView(screen.root)
    }
}