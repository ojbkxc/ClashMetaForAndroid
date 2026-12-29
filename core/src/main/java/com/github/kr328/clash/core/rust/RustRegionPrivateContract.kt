package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.RegionApproval
import com.github.kr328.clash.core.model.RegionLabelConfidence
import com.github.kr328.clash.core.model.RegionMembershipState
import com.github.kr328.clash.core.model.RegionObservation
import com.github.kr328.clash.core.model.RegionRuntimeScope
import com.github.kr328.clash.core.model.RegionStickyState
import com.github.kr328.clash.core.model.RegionSnapshot
import com.github.kr328.clash.core.model.RegionMembershipPlanner
import com.github.kr328.clash.core.model.RouteEngine

/**
 * Dormant PURE candidate. The pinned Meow controller cannot produce these
 * native-private capabilities or authenticated static/atomic receipts.
 * Do not wire the ordinary GET/PUT /proxies or URL-test history to this API.
 * It performs neither I/O nor engine mutations and does not enable Rust
 * purpose routing. Every positive native fact must come from a future
 * independently verified trusted host/adapter, never from a UI DTO.
 */
internal object RustRegionPrivateContract {
    const val PRIVATE_ADAPTER = "RegionStickyPrivateV1"
    private const val PRIVATE_PREFIX = "__lxseek_region_"
    private const val MAX_NODES = 16384
    private const val MAX_MEMBERS = 16384
    private const val MAX_RULES = 32768
    private val leafTypes = setOf("Http", "Socks5", "Hysteria2", "Vless", "AnyTLS")
    private fun digest(s: String) = s.length == 64 && s.all { it in '0'..'9' || it in 'a'..'f' }
    private fun name(s: String) = s.isNotBlank() && s.trim() == s && s.length <= 512 &&
        s.toByteArray(Charsets.UTF_8).size <= 512 && s.none { it.isISOControl() || it in ",()" }
    private fun isPrivateName(s: String) = s.startsWith(PRIVATE_PREFIX, ignoreCase = true)

    /** Static graph shape, not current mutable choice or URL-test history.
     * The fingerprint is source-static, only valid when bound to the exact
     * staged native build of this runtime generation. */
    data class Node(
        val type: String,
        val members: List<String>?, // null = real leaf
        val staticFingerprint: String?,
        val providerName: String,
        val privateRegion: Boolean,
        val publicSelectionWritable: Boolean,
    ) {
        override fun toString() = "RustRegionNode"
    }

    data class Graph(
        val nodes: Map<String, Node>,
        // Native constructor's effective DEFAULT, not /proxies/GLOBAL.now.
        val globalDefault: String,
    ) {
        fun frozen(): Graph = copy(nodes = nodes.mapValues { (_, row) ->
            row.copy(members = row.members?.toList())
        }.toMap())
        override fun toString() = "RustRegionGraph"
    }

    data class Rule(val type: String, val payload: String, val target: String, val disabled: Boolean = false) {
        override fun toString() = "RustRegionRule"
    }

    sealed interface Pick {
        data object Block : Pick
        data class Member(val id: String) : Pick {
            init { require(digest(id)) }
            override fun toString() = "RustRegionMember"
        }
    }

    /** Native-private capability handshake. The currently pinned adapter
     * has NONE of the new capabilities. Nonzero flags are requirements,
     * not evidence manufactured by the Kotlin verifier. */
    data class Capabilities(
        val privateAdapter: Boolean,
        val explicitBlock: Boolean,
        val compareAndSet: Boolean,
        val exactStagedIdentity: Boolean,
        val attributedTransport: Boolean,
    ) {
        val supported: Boolean get() = privateAdapter && explicitBlock && compareAndSet &&
            exactStagedIdentity && attributedTransport
        companion object {
            val Unavailable = Capabilities(false, false, false, false, false)
        }
    }

    data class Readback(
        val scope: RegionRuntimeScope,
        val sourceIdentity: String,
        val sourceConfigDigest: String,
        val runtimeDigest: String,
        val mode: String,
        val capabilities: Capabilities,
        val authenticatedSameInstance: Boolean,
        val completeGraph: Boolean,
        val graph: Graph,
        /** Current immediate choice of each public group. It may legitimately
         * change elsewhere; it must never be private or outside its own list. */
        val publicCurrent: Map<String, String?>,
        val rules: List<Rule>,
        val revision: Long,
        /** Native operation-correlated readback, not a caller echo. Null only
         * for a newly initialized private adapter before its first mutation. */
        val lastMutationRequestId: Long?,
        /** Native monotonic application timestamp for that operation, not
         * the time the readback was delivered to the host. */
        val lastMutationAppliedAtNanos: Long?,
        val pick: Pick,
    ) {
        override fun toString() = "RustRegionReadback"
    }

    /** Trusted compiler supplies the original *complete* public graph,
     * original authored rules, and exact intended local-rule supplement.
     * No private selectors can arrive through a subscription. */
    class Plan private constructor(
        val scope: RegionRuntimeScope,
        val sourceIdentity: String,
        val sourceConfigDigest: String,
        val runtimeDigest: String,
        val privateName: String,
        val members: List<String>,
        val graph: Graph,
        val rules: List<Rule>,
        val initial: Pick,
        internal val state: RegionStickyState,
    ) {
        override fun toString() = "RustRegionPlan"

        companion object {
            fun prepare(
                approval: RegionApproval,
                sourceSnapshot: RegionSnapshot,
                scope: RegionRuntimeScope,
                sourceConfigDigest: String,
                runtimeDigest: String,
                originalGraph: Graph,
                originalRules: List<Rule>,
                supplement: List<Rule>,
                previousMember: String? = null,
            ): Plan {
                val membership = RegionMembershipPlanner.prepare(sourceSnapshot, approval)
                require(approval.scope.engine == RouteEngine.RUST &&
                    membership.state != RegionMembershipState.SCOPE_CHANGED &&
                    membership.approvalId == approval.approvalId &&
                    scope.membershipDigest == membership.memberDigest && digest(sourceConfigDigest) && digest(runtimeDigest))
                val private = PRIVATE_PREFIX + approval.approvalId
                val graph = originalGraph.frozen()
                require(validGraph(graph) && "GLOBAL" in graph.nodes)
                require(graph.nodes.keys.none(::isPrivateName) &&
                    graph.nodes.values.none { it.privateRegion || it.providerName.isNotEmpty() ||
                        it.members.orEmpty().any(::isPrivateName) })
                val origin = requireNotNull(graph.nodes[approval.scope.originGroupId])
                require(origin.type == "Selector" && origin.providerName.isEmpty() &&
                    origin.staticFingerprint == membership.originGroupFingerprint)
                val originMembers = requireNotNull(origin.members)
                // Origin must really be a flat, provider-free manual group.
                require(originMembers.isNotEmpty() && originMembers.all { n ->
                    graph.nodes[n]?.let { it.type in leafTypes && it.providerName.isEmpty() &&
                        it.members == null && it.staticFingerprint?.let(::digest) == true } == true
                })
                require(membership.candidates.size <= 4096 &&
                    membership.candidates.map { it.id }.toSet().size == membership.candidates.size)
                val ordered = membership.candidates.map { leaf ->
                    require(leaf.eligibleLeaf && leaf.confidence == RegionLabelConfidence.UNIQUE &&
                        leaf.regionIds == setOf(approval.regionId) && leaf.id in approval.approvedIds &&
                        leaf.name in originMembers)
                    val row = requireNotNull(graph.nodes[leaf.name])
                    require(row.members == null && row.type in leafTypes && row.providerName.isEmpty() &&
                        row.staticFingerprint == leaf.fingerprint)
                    leaf.name
                }
                val orderedSet = ordered.toSet()
                require(ordered == originMembers.filter { it in orderedSet })
                require(originalRules.isNotEmpty() && originalRules.size <= MAX_RULES &&
                    supplement.isNotEmpty() && supplement.size <= MAX_RULES - originalRules.size)
                require(originalRules.last().type == "Match" &&
                    originalRules.last().payload.isEmpty() &&
                    originalRules.dropLast(1).all { it.type in authoredDomains } &&
                    originalRules.all { validRule(it) && !isPrivateName(it.target) && it.target in graph.nodes })
                require(supplement.all { validRule(it) && it.type in authoredDomains + "AND" &&
                    (it.target == private || it.target in graph.nodes) } &&
                    supplement.any { it.target == private })
                val expected = originalRules.dropLast(1) + supplement + originalRules.last()
                val state = RegionStickyState.begin(scope, membership, previousMember)
                return Plan(scope, approval.scope.source, sourceConfigDigest, runtimeDigest, private, ordered.toList(),
                    graph, expected.toList(), pick(state.selected), state)
            }
        }
    }

    private val authoredDomains = setOf("Domain", "DomainSuffix", "DomainKeyword")
    private fun validRule(rule: Rule): Boolean = !rule.disabled && name(rule.target) &&
        rule.payload.length <= 4096 && rule.payload.toByteArray(Charsets.UTF_8).size <= 4096 &&
        rule.payload.none { it.isISOControl() } &&
        (if (rule.type == "Match") rule.payload.isEmpty()
            else rule.type in authoredDomains + "AND" && rule.payload.isNotEmpty())

    private fun validGraph(graph: Graph): Boolean {
        if (graph.nodes.size !in 1..MAX_NODES || !name(graph.globalDefault)) return false
        val global = graph.nodes["GLOBAL"] ?: return false
        if (global.type != "Selector" || global.privateRegion || global.providerName.isNotEmpty()) return false
        val all = global.members ?: return false
        if (graph.globalDefault !in all) return false
        var count = 0L
        for ((key, row) in graph.nodes) {
            if (!name(key) || row.type.length !in 1..64 || row.providerName.length > 512 ||
                row.staticFingerprint?.let { !digest(it) } == true) return false
            val members = row.members ?: continue
            count += members.size
            if (count > MAX_MEMBERS || members.distinct().size != members.size ||
                members.any { it !in graph.nodes }) return false
        }
        return true
    }

    private fun pick(selected: String?): Pick = selected?.let(Pick::Member) ?: Pick.Block

    /** Never accept a standard hidden Selector or an unbounded/incomplete
     * catalogue. All original/public graph edges and GLOBAL's order/default
     * must be unchanged. Every runtime private edge is explicitly checked. */
    fun verifies(plan: Plan, observed: Readback, expectedPick: Pick, revision: Long): Boolean {
        if (!observed.capabilities.supported || !observed.authenticatedSameInstance ||
            !observed.completeGraph || observed.scope != plan.scope ||
            observed.sourceIdentity != plan.sourceIdentity || observed.sourceConfigDigest != plan.sourceConfigDigest ||
            observed.runtimeDigest != plan.runtimeDigest ||
            observed.mode != "rule" || revision <= 0L || observed.revision != revision ||
            observed.lastMutationRequestId?.let { it <= 0L } == true ||
            (observed.lastMutationRequestId == null) != (observed.lastMutationAppliedAtNanos == null) ||
            observed.lastMutationAppliedAtNanos?.let { it < 0L } == true ||
            observed.pick != expectedPick || !validGraph(observed.graph) ||
            observed.rules.size > MAX_RULES || observed.rules != plan.rules) return false
        if (expectedPick is Pick.Member && expectedPick.id !in plan.state.orderedIds) return false
        val live = observed.graph.nodes
        if (live.size != plan.graph.nodes.size + 1 || observed.graph.globalDefault != plan.graph.globalDefault ||
            live.filterKeys { it != plan.privateName } != plan.graph.nodes) return false
        val groups = plan.graph.nodes.filterValues { it.members != null }
        if (observed.publicCurrent.keys != groups.keys ||
            observed.publicCurrent["GLOBAL"] !in groups.getValue("GLOBAL").members.orEmpty() ||
            observed.publicCurrent.any { (group, current) ->
                current != null && (isPrivateName(current) || current !in groups.getValue(group).members.orEmpty())
            }) return false
        val private = live[plan.privateName] ?: return false
        return private.type == PRIVATE_ADAPTER && private.privateRegion && !private.publicSelectionWritable &&
            private.providerName.isEmpty() && private.members == plan.members &&
            private.staticFingerprint == null
        // Exact public graph == original also proves no GLOBAL/ordinary edge reaches private.
    }

    enum class EvidenceProducer { NativeAttributedTransport, GenericUrlTest, CachedHistory, Unknown }
    data class Evidence(
        val observation: RegionObservation,
        val producer: EvidenceProducer,
    ) {
        override fun toString() = "RustRegionEvidence"
    }

    data class Change(
        val scope: RegionRuntimeScope,
        val sourceIdentity: String,
        val sourceConfigDigest: String,
        val runtimeDigest: String,
        val privateName: String,
        val requestId: Long,
        val expectedRevision: Long,
        val expectedPick: Pick,
        val nextPick: Pick,
        /** Monotonic deadline of the causative observation and, for Member,
         * the target's latest confirmed transport success (whichever expires
         * first). The native CAS must verify both the deadline and current
         * evidence identity before applying, not just trust an earlier host
         * admission. A newer contradictory observation invalidates the CAS. */
        val decisionSample: RegionObservation,
        val targetEvidenceSequence: Long?,
        val targetConfirmedAtNanos: Long?,
        val validUntilNanos: Long,
    ) {
        override fun toString() = "RustRegionChange"
    }
    enum class Settlement { Applied, NotApplied, Unknown }

    /** In-memory transaction guard called only under the future host's
     * lifecycle/route mutation lock. No generic controller PUT is dispatched.
     * A native private adapter must atomically compare the exact scope,
     * membership, revision and old pick under its own route-table fence. */
    class Session private constructor(
        private val plan: Plan,
        private var sticky: RegionStickyState,
        private var revision: Long,
        private var lastMutationRequestId: Long?,
        private var lastMutationAppliedAtNanos: Long?,
    ) {
        private data class Pending(val command: Change, val state: RegionStickyState)
        private var nextRequest = 0L
        private var pending: Pending? = null
        private var admittedAtNanos: Long? = null
        private var retired = false
        private val observedSequences = HashMap<String, Long>()
        private val observedSamples = HashMap<String, Long>()
        private var lastNowNanos = -1L

        private fun deadline(sampleNanos: Long): Long =
            if (sampleNanos > Long.MAX_VALUE - RegionStickyState.HEALTH_TTL_NANOS) Long.MAX_VALUE
            else sampleNanos + RegionStickyState.HEALTH_TTL_NANOS

        /** null = no confirmed current selection (pending or retired).
         * Pick.Block is an explicit confirmed block, never generic MATCH. */
        fun confirmedPick(): Pick? = if (retired || pending != null) null else pick(sticky.selected)
        fun retire() {
            retired = true
            pending = null
            admittedAtNanos = null
            observedSequences.clear()
            observedSamples.clear()
        }

        fun observe(evidence: Evidence, nowNanos: Long): Change? {
            if (retired || pending != null || evidence.producer != EvidenceProducer.NativeAttributedTransport) return null
            val obs = evidence.observation
            if (obs.scope != plan.scope || obs.memberId !in sticky.health || obs.memberSequence < 0L ||
                obs.memberSequence <= (observedSequences[obs.memberId] ?: -1L) ||
                obs.sampledAtNanos < (observedSamples[obs.memberId] ?: -1L) ||
                nowNanos < 0L || nowNanos < lastNowNanos || obs.sampledAtNanos < 0L ||
                nowNanos < obs.sampledAtNanos ||
                nowNanos - obs.sampledAtNanos > RegionStickyState.HEALTH_TTL_NANOS) return null
            // No alternative probe may masquerade as a native transport event.
            val next = sticky.observe(obs, nowNanos)
            // Domain rejects per-member sample/sequence regressions too. Do
            // not consume a rejected sequence, including in post-retry paths.
            if (next.health.getValue(obs.memberId).sequence != obs.memberSequence) return null
            observedSequences[obs.memberId] = obs.memberSequence
            observedSamples[obs.memberId] = obs.sampledAtNanos
            lastNowNanos = nowNanos
            if (next.selected == sticky.selected) {
                sticky = next
                return null
            }
            if (revision == Long.MAX_VALUE || nextRequest == Long.MAX_VALUE) {
                retire()
                return null
            }
            val targetId = next.selected
            val targetHealth = targetId?.let { next.health.getValue(it) }
            // Initial unknown selection is allowed by begin only. A later
            // mutation to a member requires a fresh, confirmed real success.
            if (targetId != null && !next.isFreshHealthy(targetId, nowNanos)) {
                retire()
                return null
            }
            val expiry = targetHealth?.let { minOf(deadline(obs.sampledAtNanos), deadline(it.confirmedAtNanos)) }
                ?: deadline(obs.sampledAtNanos)
            val command = Change(plan.scope, plan.sourceIdentity, plan.sourceConfigDigest, plan.runtimeDigest, plan.privateName,
                ++nextRequest, revision, pick(sticky.selected), pick(next.selected), obs,
                targetHealth?.sequence, targetHealth?.confirmedAtNanos, expiry)
            pending = Pending(command, next)
            admittedAtNanos = null
            return command
        }

        /** One-shot local admission after the trusted owner obtained a fresh
         * matched readback in the same serialized runtime. It still requires
         * a native atomic CAS, never a public controller PUT. */
        fun admitOnce(change: Change, fresh: Readback, nowNanos: Long): Boolean {
            if (retired || admittedAtNanos != null || pending?.command != change || nowNanos < 0L || nowNanos < lastNowNanos) return false
            lastNowNanos = nowNanos
            if (fresh.lastMutationRequestId != lastMutationRequestId ||
                fresh.lastMutationAppliedAtNanos != lastMutationAppliedAtNanos ||
                !verifies(plan, fresh, change.expectedPick, change.expectedRevision)) {
                retire()
                return false
            }
            if (nowNanos > change.validUntilNanos) {
                // No admission means no operation can have been dispatched.
                // Exact old readback verified; release expired proposal and
                // require fresh evidence rather than an automatic retry.
                pending = null
                return false
            }
            admittedAtNanos = nowNanos
            return true
        }

        /** Applied/NotApplied require trusted final proof that no delayed
         * mutation can still occur, and fresh complete readback. Unknown is
         * unresolved, never blindly retried. Contradiction retires this scope. */
        fun settle(change: Change, outcome: Settlement, finalNoLateMutation: Boolean, readback: Readback?): Boolean {
            val active = pending ?: return false
            if (retired || active.command != change || outcome == Settlement.Unknown || !finalNoLateMutation) return false
            val appliedAt = readback?.lastMutationAppliedAtNanos
            val admission = admittedAtNanos
            if (outcome == Settlement.Applied &&
                (admission == null || appliedAt == null || appliedAt < admission || appliedAt > change.validUntilNanos)) {
                retire()
                return false
            }
            val expected = if (outcome == Settlement.Applied) change.nextPick else change.expectedPick
            val rev = if (outcome == Settlement.Applied) change.expectedRevision + 1L else change.expectedRevision
            val expectedRequest = if (outcome == Settlement.Applied) change.requestId else lastMutationRequestId
            if (readback == null || readback.lastMutationRequestId != expectedRequest ||
                (outcome == Settlement.NotApplied && appliedAt != lastMutationAppliedAtNanos) ||
                !verifies(plan, readback, expected, rev)) {
                retire()
                return false
            }
            if (outcome == Settlement.Applied) {
                sticky = active.state
                revision = rev
                lastMutationRequestId = change.requestId
                lastMutationAppliedAtNanos = appliedAt
                lastNowNanos = maxOf(lastNowNanos, requireNotNull(appliedAt))
            }
            pending = null
            admittedAtNanos = null
            return true
        }

        companion object {
            fun open(plan: Plan, native: Readback): Session? =
                // Only a freshly staged adapter, not a rediscovered old
                // selector session. The trusted host keeps exactly one guard
                // per never-reused runtime revision.
                if (native.revision == 1L && native.lastMutationRequestId == null &&
                    verifies(plan, native, plan.initial, native.revision))
                    Session(plan, plan.state, native.revision, null, null)
                else null
        }
    }
}
