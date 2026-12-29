package com.github.kr328.clash.design.model

/** Transient UI receipts only; never replace the confirmed selected member or measurements. */
class ProxyCardInteraction {
    var pendingSelection: String? = null
        private set
    var testingNodeId: String? = null
        private set

    fun selection(name: String?): Boolean {
        if (pendingSelection == name) return false
        pendingSelection = name
        return true
    }

    fun test(nodeId: String?): Boolean {
        val target = nodeId?.takeIf { it.isNotEmpty() }
        if (testingNodeId == target) return false
        testingNodeId = target
        return true
    }

    fun selecting(name: String, confirmed: Boolean, selectable: Boolean): Boolean =
        selectable && !confirmed && pendingSelection == name

    fun testing(id: String, remote: Boolean): Boolean =
        remote && id.isNotEmpty() && testingNodeId == id

    fun clear() {
        pendingSelection = null
        testingNodeId = null
    }
}
