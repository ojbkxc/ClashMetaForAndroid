package com.github.kr328.clash.design.model

/** All new starts use TUN; old local-service readiness is still represented accurately. */
enum class HomeProxyScope {
    Local, Tun, Unknown;

    companion object {
        fun resolve(running: Boolean, activeTun: Boolean?): HomeProxyScope =
            if (!running) Tun else when (activeTun) {
                true -> Tun
                false -> Local
                null -> Unknown
            }
    }
}
