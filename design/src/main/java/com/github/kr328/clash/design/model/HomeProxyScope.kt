package com.github.kr328.clash.design.model

/** Configured next start and observed ready service type are deliberately independent. */
enum class HomeProxyScope {
    Local, Tun, Unknown;

    companion object {
        fun resolve(running: Boolean, configuredTun: Boolean, activeTun: Boolean?): HomeProxyScope =
            if (!running) {
                if (configuredTun) Tun else Local
            } else when (activeTun) {
                true -> Tun
                false -> Local
                null -> Unknown
            }
    }
}
