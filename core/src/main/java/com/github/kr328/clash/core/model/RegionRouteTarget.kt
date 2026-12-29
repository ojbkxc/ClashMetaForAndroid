package com.github.kr328.clash.core.model

import java.security.MessageDigest
import java.util.Collections
import com.github.kr328.clash.common.region.RouteRegionPreset

/**
 * Pure candidate contract; no Android, IPC, network or persisted-format entry
 * point. Region IDs come exclusively from the shared proxy-page classifier
 * catalogue, not a second country list. Callers must verify actual native
 * leaf fingerprints and classify them from the same active subscription.
 */
internal enum class RouteEngine { GO, RUST }
internal enum class FixedRouteKind { LEAF, SELECTOR, LEGACY_EXACT }
internal enum class RegionLabelConfidence { UNIQUE, AMBIGUOUS, UNKNOWN }
internal enum class RegionMembershipState { READY, NEEDS_RESELECT, NO_CANDIDATES, SCOPE_CHANGED }

internal sealed interface RouteTarget {
    data class Fixed(val name: String, val fingerprint: String, val kind: FixedRouteKind) : RouteTarget {
        init {
            require(validHistoricalFixedName(name) &&
                (digest(fingerprint) || (kind == FixedRouteKind.LEGACY_EXACT && fingerprint.isEmpty())))
        }
        override fun toString() = "RouteTarget.Fixed"
    }
    data class Region(val approval: RegionApproval) : RouteTarget {
        override fun toString() = "RouteTarget.Region"
    }
}

internal data class RegionSourceScope(
    val profileId: String,
    val engine: RouteEngine,
    val source: String,
    val originGroupId: String,
    val originGroupIdentity: String, // actual static group lineage; not a UI tab index or selected node
) {
    init {
        require(Regex("[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}").matches(profileId) && digest(source))
        require(validName(originGroupId) && digest(originGroupIdentity))
    }
    override fun toString() = "RegionSourceScope"
}

/** Actual leaf name and source-static fingerprint. Region membership
 * and confidence are computed by the shared classifier, never by a raw
 * caller-supplied filter or a UI item claiming it is a country. */
internal class RegionLeaf(
    val name: String,
    val fingerprint: String,
    regionIds: Set<String>,
    val confidence: RegionLabelConfidence,
    val eligibleLeaf: Boolean,
) {
    val regionIds: Set<String> = frozenSet(regionIds)
    init {
        require(validName(name) && digest(fingerprint) && this.regionIds.size <= 32 && this.regionIds.all(::regionId))
        require(confidence != RegionLabelConfidence.UNIQUE || this.regionIds.size == 1)
    }
    val id: String = hash("region-leaf-v1", name, fingerprint)
    fun copy(name: String = this.name, fingerprint: String = this.fingerprint,
             regionIds: Set<String> = this.regionIds, confidence: RegionLabelConfidence = this.confidence,
             eligibleLeaf: Boolean = this.eligibleLeaf) = RegionLeaf(name, fingerprint, regionIds, confidence, eligibleLeaf)
    override fun equals(other: Any?) = other is RegionLeaf && name == other.name &&
        fingerprint == other.fingerprint && regionIds == other.regionIds &&
        confidence == other.confidence && eligibleLeaf == other.eligibleLeaf
    override fun hashCode() = java.util.Objects.hash(name, fingerprint, regionIds, confidence, eligibleLeaf)
    override fun toString() = "RegionLeaf"
}

internal class RegionSnapshot(
    val scope: RegionSourceScope,
    val generation: String,
    val originGroupFingerprint: String, // exact current ordered membership/declaration digest
    val classifierVersion: Int,
    regionIds: Set<String>,
    leaves: List<RegionLeaf>,
) {
    val regionIds: Set<String> = frozenSet(regionIds)
    /** The trusted host provides actual origin static order, never UI sort. */
    val leaves: List<RegionLeaf> = frozenList(leaves)
    init {
        require(digest(generation) && digest(originGroupFingerprint) && classifierVersion > 0)
        require(this.regionIds.size <= 249 && this.regionIds.all(::regionId))
        require(this.leaves.size <= 4096 && this.leaves.map { it.name }.distinct().size == this.leaves.size &&
            this.leaves.all { this.regionIds.containsAll(it.regionIds) })
    }

    /** Candidate label claims alone cannot authorize membership. Re-evaluate the
     * exact active shared classifier; preserve native origin order. The host
     * still must prove that this ordered source and fingerprint are genuine. */
    fun candidates(id: String): List<RegionLeaf> {
        require(id in regionIds)
        return frozenList(leaves.filter { it.eligibleLeaf && it.confidence == RegionLabelConfidence.UNIQUE &&
            it.regionIds == setOf(id) && RouteRegionPreset.classifyAutomatic(it.name) == id })
    }

    fun copy(scope: RegionSourceScope = this.scope, generation: String = this.generation,
             originGroupFingerprint: String = this.originGroupFingerprint, classifierVersion: Int = this.classifierVersion,
             regionIds: Set<String> = this.regionIds, leaves: List<RegionLeaf> = this.leaves) =
        RegionSnapshot(scope, generation, originGroupFingerprint, classifierVersion, regionIds, leaves)

    override fun toString() = "RegionSnapshot"
}

/** User approves this bounded set of exact identities, not a guessed physical
 * egress. New names, changed credentials, or a changed classifier version
 * do not acquire authorization silently. Store a shared approval by digest
 * for multiple routes to avoid duplicating 4096 identities per binding. */
internal class RegionApproval(
    val scope: RegionSourceScope,
    val originGroupFingerprint: String,
    val regionId: String,
    val classifierVersion: Int,
    approvedIds: Set<String>,
) {
    val approvedIds: Set<String> = frozenSet(approvedIds)
    init {
        require(regionId(regionId) && digest(originGroupFingerprint) && classifierVersion > 0)
        require(this.approvedIds.size in 1..4096 && this.approvedIds.all(::digest))
    }
    val approvalId: String = hash(
        "region-approval-v1", scope.profileId, scope.engine.name, scope.source,
        scope.originGroupId, scope.originGroupIdentity, originGroupFingerprint, regionId,
        classifierVersion.toString(), *this.approvedIds.sorted().toTypedArray(),
    )
    override fun equals(other: Any?) = other is RegionApproval && scope == other.scope &&
        originGroupFingerprint == other.originGroupFingerprint && regionId == other.regionId &&
        classifierVersion == other.classifierVersion && approvedIds == other.approvedIds
    override fun hashCode() = java.util.Objects.hash(scope, originGroupFingerprint, regionId, classifierVersion, approvedIds)
    override fun toString() = "RegionApproval"
}

internal class RegionMembership(
    val state: RegionMembershipState,
    val generation: String,
    val originGroupFingerprint: String,
    val approvalId: String,
    candidates: List<RegionLeaf>,
    val addedCount: Int,
    val missingCount: Int,
) {
    val candidates: List<RegionLeaf> = frozenList(candidates)
    init {
        require(digest(generation) && digest(originGroupFingerprint) && digest(approvalId))
        require(addedCount in 0..4096 && missingCount in 0..4096 && this.candidates.size <= 4096 &&
            this.candidates.map { it.id }.distinct().size == this.candidates.size)
        require(this.candidates.all { it.eligibleLeaf && it.confidence == RegionLabelConfidence.UNIQUE &&
            RouteRegionPreset.classifyAutomatic(it.name) == it.regionIds.singleOrNull() })
        require(this.candidates.flatMap { it.regionIds }.distinct().size <= 1)
        require(state != RegionMembershipState.READY || this.candidates.isNotEmpty())
        require(state != RegionMembershipState.NO_CANDIDATES && state != RegionMembershipState.SCOPE_CHANGED ||
            this.candidates.isEmpty())
    }
    val memberDigest: String = hash("region-members-v1", approvalId, generation, originGroupFingerprint,
        *this.candidates.map { it.id }.toTypedArray())
    override fun toString() = "RegionMembership($state)"
}

internal object RegionMembershipPlanner {
    fun approve(snapshot: RegionSnapshot, id: String): RegionApproval {
        val members = snapshot.candidates(id)
        return RegionApproval(snapshot.scope, snapshot.originGroupFingerprint, id, snapshot.classifierVersion,
            members.map { it.id }.toSet())
    }

    fun prepare(snapshot: RegionSnapshot, approval: RegionApproval): RegionMembership {
        val scopeMatches = snapshot.scope == approval.scope && snapshot.classifierVersion == approval.classifierVersion
        if (!scopeMatches) return RegionMembership(RegionMembershipState.SCOPE_CHANGED, snapshot.generation,
            snapshot.originGroupFingerprint, approval.approvalId, emptyList(), 0, approval.approvedIds.size)
        val candidates = if (approval.regionId in snapshot.regionIds) snapshot.candidates(approval.regionId) else emptyList()
        val retained = candidates.filter { it.id in approval.approvedIds }
        val addedCount = candidates.size - retained.size
        val missingCount = approval.approvedIds.size - retained.size
        val state = when {
            retained.isEmpty() && addedCount > 0 -> RegionMembershipState.NEEDS_RESELECT
            retained.isEmpty() -> RegionMembershipState.NO_CANDIDATES
            addedCount > 0 || missingCount > 0 || snapshot.originGroupFingerprint != approval.originGroupFingerprint ->
                RegionMembershipState.NEEDS_RESELECT
            else -> RegionMembershipState.READY
        }
        // A degraded approved subset is usable; unknown replacements aren't.
        return RegionMembership(state, snapshot.generation, snapshot.originGroupFingerprint,
            approval.approvalId, retained, addedCount, missingCount)
    }
}

/** Actual engine/native evidence only: no single URL test, latency ranking,
 * synthetic UID or network-transition timeout may be called confirmed failure.
 * Producing such evidence is deliberately outside this pure candidate. */
internal enum class RegionHealth { UNKNOWN, CONFIRMED_HEALTHY, CONFIRMED_FAILED }
internal enum class RegionHealthEvent { PROBE_INCONCLUSIVE, TRANSPORT_SUCCESS, CONFIRMED_TRANSPORT_FAILURE }

internal data class RegionRuntimeScope(
    val membershipDigest: String,
    val runtimeRevision: String,
    val networkEpoch: String,
) {
    init { require(digest(membershipDigest) && runtimeRevision.isNotBlank() && networkEpoch.isNotBlank()) }
    override fun toString() = "RegionRuntimeScope"
}

internal data class RegionObservation(val scope: RegionRuntimeScope, val memberId: String,
                                      val memberSequence: Long, val sampledAtNanos: Long,
                                      val event: RegionHealthEvent)
internal data class RegionMemberHealth(
    val value: RegionHealth = RegionHealth.UNKNOWN,
    val sequence: Long = -1L,
    /** Last accepted per-member sample time, even if inconclusive. */
    val sampledAtNanos: Long = -1L,
    /** Actual success/failure time; an inconclusive probe cannot extend it. */
    val confirmedAtNanos: Long = -1L,
)

/** Reducer is called under a generation-owned serialization gate. Native
 * runtime integration must actually honor this selection or explicitly return
 * unavailable; this model is NOT a routing or readiness receipt. */
internal class RegionStickyState private constructor(
    val scope: RegionRuntimeScope,
    orderedIds: List<String>,
    val selected: String?,
    health: Map<String, RegionMemberHealth>,
    val lastNowNanos: Long,
) {
    val orderedIds: List<String> = frozenList(orderedIds)
    val health: Map<String, RegionMemberHealth> = Collections.unmodifiableMap(LinkedHashMap(health))

    /** Evidence is valid for a bounded monotonic interval. Stale successes
     * are not eligible failover candidates; expiry alone is not a successful
     * recovery. The active member stays sticky until a confirmed failure. */
    fun isFreshHealthy(memberId: String, nowNanos: Long): Boolean =
        nowNanos >= lastNowNanos && freshHealthy(health[memberId], nowNanos)

    fun observe(observation: RegionObservation, nowNanos: Long): RegionStickyState {
        if (observation.scope != scope || observation.memberId !in health ||
            observation.memberSequence < 0 || nowNanos < lastNowNanos ||
            !freshTime(observation.sampledAtNanos, nowNanos)) return this
        val previous = health.getValue(observation.memberId)
        if (observation.memberSequence <= previous.sequence ||
            observation.sampledAtNanos < previous.sampledAtNanos) return this
        val nextValue = when (observation.event) {
            RegionHealthEvent.PROBE_INCONCLUSIVE -> previous.value
            RegionHealthEvent.TRANSPORT_SUCCESS -> RegionHealth.CONFIRMED_HEALTHY
            RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE -> RegionHealth.CONFIRMED_FAILED
        }
        val nextConfirmed = if (observation.event == RegionHealthEvent.PROBE_INCONCLUSIVE)
            previous.confirmedAtNanos else observation.sampledAtNanos
        val nextHealth = health + (observation.memberId to RegionMemberHealth(nextValue,
            observation.memberSequence, observation.sampledAtNanos, nextConfirmed))

        val nextSelected = when {
            // After losing a selected member, only a new, real same-region
            // success can reopen a blocked target. A clock tick, unknown
            // candidate, stale success or inconclusive test cannot reopen it.
            selected == null -> observation.memberId.takeIf { observation.event == RegionHealthEvent.TRANSPORT_SUCCESS }
            nextHealth[selected]?.value == RegionHealth.CONFIRMED_FAILED ->
                orderedIds.firstOrNull { freshHealthy(nextHealth[it], nowNanos) }
            else -> selected
        }
        return RegionStickyState(scope, orderedIds, nextSelected, nextHealth, nowNanos)
    }

    companion object {
        const val HEALTH_TTL_NANOS = 15_000_000_000L

        private fun freshTime(sampledAtNanos: Long, nowNanos: Long): Boolean =
            sampledAtNanos >= 0 && nowNanos >= sampledAtNanos && nowNanos - sampledAtNanos <= HEALTH_TTL_NANOS

        private fun freshHealthy(health: RegionMemberHealth?, nowNanos: Long): Boolean =
            health?.value == RegionHealth.CONFIRMED_HEALTHY && freshTime(health.confirmedAtNanos, nowNanos)

        fun begin(scope: RegionRuntimeScope, membership: RegionMembership, previousMember: String? = null): RegionStickyState {
            require(scope.membershipDigest == membership.memberDigest)
            val members = membership.candidates.map { it.id }
            require(members.distinct().size == members.size)
            val health = members.associateWith { RegionMemberHealth() }
            // Initial approved selection is only a proposal awaiting actual
            // transport/readback. It does not mean CONFIRMED_HEALTHY.
            return RegionStickyState(scope, members, previousMember?.takeIf { it in members } ?: members.firstOrNull(), health, -1L)
        }
    }
    override fun toString() = "RegionStickyState"
}

private fun regionId(id: String) = RouteRegionPreset.patternForRegionId(id) != null
private fun <T> frozenList(values: Collection<T>): List<T> = Collections.unmodifiableList(ArrayList(values))
private fun <T> frozenSet(values: Collection<T>): Set<T> = Collections.unmodifiableSet(LinkedHashSet(values))

private fun digest(value: String) = value.length == 64 && value.all { it in '0'..'9' || it in 'a'..'f' }
private fun validHistoricalFixedName(value: String) = value.isNotBlank() && value.length <= 256 &&
    value.toByteArray(Charsets.UTF_8).size <= 512 && value.none { it.isISOControl() || it == ',' } &&
    value !in setOf("DIRECT", "REJECT", "GLOBAL")
private fun validName(value: String) = validHistoricalFixedName(value) && value.none { it == '(' || it == ')' }

/** Length framed, UTF-8 and domain-separated to avoid concatenation ambiguity. */
private fun hash(domain: String, vararg values: String): String {
    val md = MessageDigest.getInstance("SHA-256")
    for (value in arrayOf(domain, *values)) {
        val bytes = value.toByteArray(Charsets.UTF_8)
        md.update(java.nio.ByteBuffer.allocate(4).putInt(bytes.size).array())
        md.update(bytes)
    }
    return md.digest().joinToString("") { "%02x".format(it.toInt() and 255) }
}
