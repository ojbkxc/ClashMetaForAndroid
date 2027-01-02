package com.github.kr328.clash

import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.design.PluginCenterDesign
import kotlinx.coroutines.isActive

/** Host installation and trust admission are intentionally separate from navigation. */
class PluginCenterActivity : BaseActivity<PluginCenterDesign>() {
    override suspend fun main() {
        if (!Clash.isRust) { finish(); return }
        setContentDesign(PluginCenterDesign(this))
        while (isActive) events.receive()
    }
}
