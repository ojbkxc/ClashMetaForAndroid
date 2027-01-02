package com.github.kr328.clash.design.model

import com.github.kr328.clash.design.model.OptionalPluginPresentation as P
import kotlinx.coroutines.CancellationException

/** Optional presentation session for a trusted native adapter. All calls must
 * remain serialized by its owning view controller. No default host or trust. */
class PluginCenterSession(private val host: Host?) : AutoCloseable {
    interface Host : AutoCloseable {
        val owner: String
        val session: String
        suspend fun readback(): P.Snapshot?
        /** Native host separately verifies and authorizes the exact proposal. */
        suspend fun authorize(proposal: P.Proposal): String?
        suspend fun apply(request: P.Request): Result
    }
    data class Result(val receipt: P.Receipt, val readback: P.Snapshot?)
    private var model = host?.let { P(it.owner, it.session) }
    private var displayed: P.Proposal? = null
    private var busy = false
    private var closed = false
    val snapshot: P.Snapshot? get() = model?.snapshot
    val pending: Boolean get() = busy || model?.pending == true

    suspend fun refresh(): Boolean {
        val p = model ?: return false
        val h = host ?: return false
        if (pending || closed) return false
        displayed = null; busy = true
        return try {
            val data = h.readback()
            if (closed || model !== p) false else p.observe(data).also { if (!it) close() }
        } catch (e: CancellationException) { close(); throw e }
        catch (_: Exception) { close(); false }
        finally { busy = false }
    }
    fun review(id: String, action: P.Action): P.Proposal? {
        if (pending || closed) return null
        return model?.review(id,action).also { displayed = it }
    }
    fun dismiss(proposal: P.Proposal) {
        if (displayed !== proposal) return
        displayed = null; model?.dismiss(proposal)
    }
    suspend fun confirm(proposal: P.Proposal): P.Settlement {
        if (pending || closed || displayed !== proposal) return P.Settlement.Ignored
        val p = model ?: return P.Settlement.Ignored
        val h = host ?: return P.Settlement.Ignored
        displayed = null; busy = true
        return try {
            val id = h.authorize(proposal)
            if (closed || model !== p) return P.Settlement.Ignored
            if (id == null) { p.dismiss(proposal); return P.Settlement.Ignored }
            val request = p.expect(proposal,id) ?: return P.Settlement.Ignored
            val result = h.apply(request)
            if (closed || model !== p) P.Settlement.Ignored
            else p.settle(request,result.receipt,result.readback).also { if (it == P.Settlement.Unknown) close() }
        } catch (e: CancellationException) { close(); throw e }
        catch (_: Exception) { close(); P.Settlement.Unknown }
        finally { busy = false }
    }
    override fun close() {
        if (closed) return
        closed = true; displayed = null; model?.close(); model = null
        try { host?.close() } catch (_: Exception) { }
    }
}
