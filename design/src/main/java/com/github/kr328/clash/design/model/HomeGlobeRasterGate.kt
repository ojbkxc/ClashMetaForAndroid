package com.github.kr328.clash.design.model

/** UI-thread-only state fence for a single bounded background bitmap rebuild.
 * Catalog/traffic changes do not affect Key unless camera/size/state changes.
 * Rejected/cancelled requests cannot publish a stale texture on reattachment. */
class HomeGlobeRasterGate {
    data class Key(val size: Int,val latitude: Double,val longitude: Double,val running: Boolean)
    class Ticket internal constructor(val key: Key,val epoch: Long)
    var desired: Key? = null
        private set
    private var epoch=0L
    private var attempted=false
    private var pending: Ticket?=null

    fun update(key: Key?): Boolean {
        if(desired==key)return false
        epoch++
        desired=key
        attempted=false
        pending=null
        return true
    }

    fun begin(visible: Boolean): Ticket? {
        val key=desired?:return null
        if(!visible || attempted)return null
        attempted=true
        return Ticket(key,epoch).also{pending=it}
    }

    fun cancelPending() {
        if(pending==null)return
        epoch++
        pending=null
        attempted=false
    }

    /** At most one completion and only while the same visible key is desired.
     * A visible failure counts as an attempt; do not retry on every frame. */
    fun finish(ticket: Ticket, visible: Boolean): Boolean {
        if(pending!=ticket || desired!=ticket.key || epoch!=ticket.epoch)return false
        pending=null
        if(!visible){epoch++;attempted=false}
        return visible
    }
}
