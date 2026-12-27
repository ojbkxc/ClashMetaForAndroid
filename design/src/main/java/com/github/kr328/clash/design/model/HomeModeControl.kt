package com.github.kr328.clash.design.model

import com.github.kr328.clash.core.model.TunnelState

/** Only a mode that is different from the actual core mode can be switched. */
data class HomeModeControl(val running: Boolean, val pending: Boolean, val selected: Boolean) {
    val canSwitch: Boolean get() = running && !pending && !selected

    companion object {
        /** The title can toggle only an established, confirmed Rule/Global mode. */
        fun nextMode(current: TunnelState.Mode?, ready: Boolean, pending: Boolean): TunnelState.Mode? =
            if (!ready || pending) null else when (current) {
                TunnelState.Mode.Rule -> TunnelState.Mode.Global
                TunnelState.Mode.Global -> TunnelState.Mode.Rule
                else -> null
            }
    }
}
