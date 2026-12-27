package com.github.kr328.clash.design.model

/** Only a mode that is different from the actual core mode can be switched. */
data class HomeModeControl(val running: Boolean, val pending: Boolean, val selected: Boolean) {
    val canSwitch: Boolean get() = running && !pending && !selected
}
