package com.github.kr328.clash

import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.design.ToolsDesign
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select

class ToolsActivity : BaseActivity<ToolsDesign>() {
    override suspend fun main() {
        val page = ToolsDesign(this)
        setContentDesign(page)
        while (isActive) {
            select<Unit> {
                events.onReceive { }
                page.requests.onReceive {
                    if (activityStarted && it == ToolsDesign.Request.Connections)
                        startActivity(ConnectionsActivity::class.intent)
                }
            }
        }
    }
}
