package com.github.kr328.clash.design.model

import com.github.kr328.clash.service.traffic.TrafficHistoryClearResult
import com.github.kr328.clash.service.traffic.TrafficHistoryDimension
import com.github.kr328.clash.service.traffic.TrafficHistoryLedgerView
import com.github.kr328.clash.service.traffic.TrafficHistoryPeriod
import com.github.kr328.clash.service.traffic.TrafficHistoryPeriodView
import com.github.kr328.clash.service.traffic.TrafficHistoryRankKind
import com.github.kr328.clash.service.traffic.TrafficHistoryRead
import com.github.kr328.clash.service.traffic.TrafficHistoryScope
import java.util.Calendar
import java.util.GregorianCalendar
import java.util.TimeZone
import java.util.UUID

/**
 * Unwired history-only home presentation. Every row comes from the real
 * service authority's immutable readAll receipt; the live ranking and its
 * Previous sample cache are never history input. This class does not read,
 * write, schedule, import, start a VPN, or open a connection screen.
 */
class HomeTrafficHistoryPresentation {
    enum class Status { HIDDEN, AVAILABLE, PREVIOUS, UNAVAILABLE, CLEAR_CONFIRMATION, CLEARING }

    class ReadTicket internal constructor(val scope: TrafficHistoryScope) {
        override fun toString() = "HistoryReadTicket(<redacted>)"
    }

    class ClearPrompt internal constructor(
        val scope: TrafficHistoryScope, val expectedEpoch: UUID, val expectedRevision: Long,
    ) {
        override fun toString() = "HistoryClearPrompt(<redacted>)"
    }

    class ClearCommand internal constructor(
        val scope: TrafficHistoryScope, val expectedEpoch: UUID, val expectedRevision: Long,
    ) {
        override fun toString() = "HistoryClearCommand(<redacted>)"
    }

    class View internal constructor(
        val status: Status,
        val period: TrafficHistoryPeriod,
        val data: TrafficHistoryPeriodView?,
        val asOfCivilDay: Int?,
        val calendarZoneId: String?,
        val canClear: Boolean,
        val canOpenActiveConnections: Boolean,
    ) {
        val visible: Boolean get() = status != Status.HIDDEN
        override fun toString() = "HistoryView(<redacted>)"
    }

    companion object {
        val periodOrder: List<TrafficHistoryPeriod> = listOf(
            TrafficHistoryPeriod.TODAY, TrafficHistoryPeriod.THIS_MONTH, TrafficHistoryPeriod.LAST_MONTH,
        )
        private val dimensions = TrafficHistoryDimension.entries.toSet()
        private val zeroId = UUID(0, 0)

        private val zones = TimeZone.getAvailableIDs().toHashSet()

        // Match the service's API-21-compatible Gregorian calendar basis.
        // No java.time runtime dependency, guessed offsets or UTC rebucketing.
        private fun civilCalendar(nowMillis: Long, zoneId: String): GregorianCalendar? = runCatching {
            require(nowMillis >= 0 && zoneId.length in 1..128 && zoneId in zones &&
                (zoneId == "UTC" || '/' in zoneId))
            GregorianCalendar(TimeZone.getTimeZone(zoneId)).apply {
                timeInMillis = nowMillis
                dateKey(this)
            }
        }.getOrNull()

        private fun dateKey(day: Calendar): Int {
            require(day.get(Calendar.ERA) == GregorianCalendar.AD && day.get(Calendar.YEAR) in 1970..9999)
            return day.get(Calendar.YEAR) * 10_000 +
                (day.get(Calendar.MONTH) + 1) * 100 + day.get(Calendar.DAY_OF_MONTH)
        }

        private fun add(a: Long, b: Long): Long {
            require(a >= 0 && b >= 0 && a <= Long.MAX_VALUE - b)
            return a + b
        }

        /**
         * Defense-in-depth for future verified Binder receipt reconstruction.
         * This is not an authorizer: service scope/receipt provenance is still mandatory.
         */
        private fun validLedger(ledger: TrafficHistoryLedgerView): Boolean = runCatching {
            require(ledger.scope.profileId != zeroId && ledger.dataEpoch != zeroId &&
                ledger.revision > 0 && ledger.partial)
            val day = requireNotNull(civilCalendar(ledger.asOfMillis, ledger.zoneId))
            val todayKey = dateKey(day)
            require(todayKey == ledger.asOfCivilDay)
            val monthStart = (day.clone() as GregorianCalendar).apply { set(Calendar.DAY_OF_MONTH, 1) }
            val lastEnd = (monthStart.clone() as GregorianCalendar).apply { add(Calendar.DAY_OF_MONTH, -1) }
            val lastStart = (lastEnd.clone() as GregorianCalendar).apply { set(Calendar.DAY_OF_MONTH, 1) }
            val ranges = mapOf(
                TrafficHistoryPeriod.TODAY to (todayKey to todayKey),
                TrafficHistoryPeriod.THIS_MONTH to (dateKey(monthStart) to todayKey),
                TrafficHistoryPeriod.LAST_MONTH to (dateKey(lastStart) to dateKey(lastEnd)),
            )
            require(ledger.periods.keys == ranges.keys)
            for ((period, bounds) in ranges) {
                val value = ledger.periods.getValue(period)
                require(value.firstDay == bounds.first && value.lastDay == bounds.second)
                add(value.upload, value.download)
                require(value.rows.keys == dimensions)
                for (rows in value.rows.values) {
                    require(rows.size <= 20 && rows.count { it.kind == TrafficHistoryRankKind.NAMED } <= 18)
                    val named = HashSet<String>()
                    var unknown = false
                    var other = false
                    var up = 0L
                    var down = 0L
                    for (row in rows) {
                        require(row.upload >= 0 && row.download >= 0 && (row.upload > 0 || row.download > 0))
                        when (row.kind) {
                            TrafficHistoryRankKind.NAMED -> require(row.label.isNotBlank() &&
                                row.label.length <= 128 && row.label.toByteArray(Charsets.UTF_8).size <= 256 &&
                                row.label.trim() == row.label &&
                                row.label.toByteArray(Charsets.UTF_8).toString(Charsets.UTF_8) == row.label &&
                                row.label.none { it.isISOControl() || it in '\u202a'..'\u202e' ||
                                    it in '\u2066'..'\u2069' || it == '\ufffd' } && named.add(row.label))
                            TrafficHistoryRankKind.UNKNOWN -> {
                                require(row.label.isEmpty() && !unknown)
                                unknown = true
                            }
                            TrafficHistoryRankKind.OTHER -> {
                                require(row.label.isEmpty() && !other)
                                other = true
                            }
                        }
                        up = add(up, row.upload)
                        down = add(down, row.download)
                    }
                    require(up == value.upload && down == value.download)
                }
                require(ledger.everRecorded || value.upload == 0L && value.download == 0L)
            }
            val today = ledger.periods.getValue(TrafficHistoryPeriod.TODAY)
            val month = ledger.periods.getValue(TrafficHistoryPeriod.THIS_MONTH)
            require(today.upload <= month.upload && today.download <= month.download)
        }.isSuccess

        private fun samePeriod(a: TrafficHistoryPeriodView, b: TrafficHistoryPeriodView): Boolean =
            a.firstDay == b.firstDay && a.lastDay == b.lastDay && a.upload == b.upload &&
                a.download == b.download && dimensions.all { dimension ->
                val x = a.rows.getValue(dimension)
                val y = b.rows.getValue(dimension)
                x.size == y.size && x.indices.all { i ->
                    x[i].kind == y[i].kind && x[i].label == y[i].label &&
                        x[i].upload == y[i].upload && x[i].download == y[i].download
                }
            }

        private fun knownClearReceipt(previous: TrafficHistoryLedgerView, next: TrafficHistoryLedgerView): Boolean =
            validLedger(next) && next.scope == previous.scope && previous.revision < Long.MAX_VALUE &&
                next.revision == previous.revision + 1L && next.dataEpoch != previous.dataEpoch &&
                next.zoneId == previous.zoneId && next.asOfCivilDay >= previous.asOfCivilDay &&
                next.everRecorded == previous.everRecorded && next.periods.values.all { p ->
                    p.upload == 0L && p.download == 0L && p.rows.values.all { it.isEmpty() }
                }
    }

    private var scope: TrafficHistoryScope? = null
    private var confirmedScope = false
    private var ledger: TrafficHistoryLedgerView? = null
    private var fresh = false
    private var read: ReadTicket? = null
    private var prompt: ClearPrompt? = null
    private var clear: ClearCommand? = null
    // A user-confirmed clear may commit even if the response is lost. Do not
    // re-display old rows until an independent durable read settles it.
    private var awaitingClearReadback = false
    private var missingAfterRecorded = false
    private var selected = TrafficHistoryPeriod.TODAY

    /** Selected imported profile must be independently verified even offline. */
    fun confirmScope(verified: TrafficHistoryScope?) {
        if (scope != verified) {
            retireRequests()
            ledger = null
            awaitingClearReadback = false
            missingAfterRecorded = false
            selected = TrafficHistoryPeriod.TODAY
            scope = verified
        }
        confirmedScope = verified != null
    }

    /** Profile changed/reload before selected scope is confirmed. Never expose old rows. */
    fun invalidateScopeConfirmation() {
        confirmedScope = false
        retireRequests()
    }

    /** Foreground view retirement. Keep only a past display state for this same scope. */
    fun pause() {
        retireRequests()
    }

    private fun retireRequests() {
        fresh = false
        read = null
        prompt = null
        clear = null
    }

    /** One readAll ticket only, regardless of selection or repeated taps. */
    fun beginRead(): ReadTicket? {
        val current = scope?.takeIf { confirmedScope } ?: return null
        if (read != null || prompt != null || clear != null) return null
        return ReadTicket(current).also { read = it }
    }

    /** The callback must originate from the authenticated private service. */
    fun finishRead(ticket: ReadTicket, result: TrafficHistoryRead): Boolean {
        if (read !== ticket || !confirmedScope || scope != ticket.scope) return false
        read = null
        if (result is TrafficHistoryRead.Available && acceptLedger(ticket.scope, result.ledger)) {
            fresh = true
            awaitingClearReadback = false
            missingAfterRecorded = false
            return true
        }
        // Unexpected durable absence is not evidence of a verified clear;
        // retain the shell but suppress rows until authoritative read-back.
        if (result is TrafficHistoryRead.Missing && ledger?.everRecorded == true) missingAfterRecorded = true
        fresh = false
        return result is TrafficHistoryRead.Missing && ledger == null
    }

    private fun acceptLedger(expected: TrafficHistoryScope, incoming: TrafficHistoryLedgerView): Boolean {
        if (incoming.scope != expected || !validLedger(incoming)) return false
        val old = ledger
        if (old != null) {
            if (incoming.revision < old.revision || incoming.zoneId != old.zoneId ||
                incoming.asOfCivilDay < old.asOfCivilDay || (old.everRecorded && !incoming.everRecorded)) return false
            if (incoming.revision == old.revision &&
                (incoming.dataEpoch != old.dataEpoch || incoming.everRecorded != old.everRecorded ||
                    (incoming.asOfCivilDay == old.asOfCivilDay && periodOrder.any {
                        !samePeriod(old.periods.getValue(it), incoming.periods.getValue(it))
                    }))) return false
        }
        ledger = incoming
        return true
    }

    /** Selection is purely local: no network, new read or mutation. */
    fun selectPeriod(period: TrafficHistoryPeriod) {
        if (clear == null && prompt == null) selected = period
    }

    /**
     * At day rollover, keep the card shell if ever recorded, but do not
     * display yesterday's relative "Today" or last-month rows as current.
     * activeConnectionAllowed comes from the independent real live gate.
     */
    fun view(nowMillis: Long, activeConnectionAllowed: Boolean): View {
        val known = ledger?.takeIf { confirmedScope && it.scope == scope && it.everRecorded }
            ?: return View(Status.HIDDEN, selected, null, null, null, false, false)
        val sameDay = civilCalendar(nowMillis, known.zoneId)?.let(::dateKey) == known.asOfCivilDay
        val state = when {
            clear != null -> Status.CLEARING
            prompt != null -> Status.CLEAR_CONFIRMATION
            !sameDay || awaitingClearReadback || missingAfterRecorded -> Status.UNAVAILABLE
            !fresh -> Status.PREVIOUS
            else -> Status.AVAILABLE
        }
        return View(state, selected, known.periods[selected].takeIf {
            sameDay && !awaitingClearReadback && !missingAfterRecorded
        },
            known.asOfCivilDay, known.zoneId,
            state == Status.AVAILABLE && read == null,
            activeConnectionAllowed && prompt == null && clear == null)
    }

    /** UI shows an explicit all-period current-profile/engine confirmation first. */
    fun requestClearConfirmation(nowMillis: Long): ClearPrompt? {
        val previous = ledger ?: return null
        if (!view(nowMillis, false).canClear) return null
        return ClearPrompt(previous.scope, previous.dataEpoch, previous.revision).also { prompt = it }
    }

    fun cancelClearConfirmation(expected: ClearPrompt) {
        if (prompt === expected) prompt = null
    }

    /** No destructive operation is possible merely by selecting a period. */
    fun confirmClear(expected: ClearPrompt, nowMillis: Long): ClearCommand? {
        if (prompt !== expected || !confirmedScope || expected.scope != scope) return null
        val previous = ledger ?: return null
        val sameDay = civilCalendar(nowMillis, previous.zoneId)?.let(::dateKey) == previous.asOfCivilDay
        if (!fresh || !sameDay || previous.dataEpoch != expected.expectedEpoch ||
            previous.revision != expected.expectedRevision) {
            prompt = null
            fresh = false
            return null
        }
        prompt = null
        awaitingClearReadback = true
        return ClearCommand(expected.scope, expected.expectedEpoch, expected.expectedRevision).also { clear = it }
    }

    /**
     * Caller performs the one bounded, user-authorized CAS. An ambiguous
     * failure is not success; a fresh independent readAll is needed.
     */
    fun finishClear(command: ClearCommand, result: TrafficHistoryClearResult): Boolean {
        if (clear !== command || !confirmedScope || command.scope != scope) return false
        clear = null
        val previous = ledger ?: return false
        if (command.expectedEpoch != previous.dataEpoch || command.expectedRevision != previous.revision ||
            result !is TrafficHistoryClearResult.Cleared || !knownClearReceipt(previous, result.ledger)) {
            fresh = false
            return false
        }
        ledger = result.ledger
        awaitingClearReadback = false
        missingAfterRecorded = false
        fresh = true
        return true
    }
}
