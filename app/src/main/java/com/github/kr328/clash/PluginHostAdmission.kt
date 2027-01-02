package com.github.kr328.clash

/** Read-only OS identity admission. Acceptance is not a connection, capability or grant. */
internal object PluginHostAdmission {
    private val sha = Regex("[0-9a-f]{64}")
    data class Trust(val packageName:String,val serviceClass:String,val sha256:String,
                     val minCode:Long,val maxCode:Long,val bindPermission:String?)
    data class Identity(val packageName:String,val serviceClass:String,val uid:Int,val versionCode:Long,
                        val lastUpdateTime:Long,val signer:String)
    data class Observed(val packageName:String,val serviceClass:String,val uid:Int,val versionCode:Long,
                        val lastUpdateTime:Long,val currentSigners:List<String>,val packagesForUid:Set<String>,
                        val sharedUserId:String?,val enabled:Boolean,val exported:Boolean,val bindPermission:String?,
                        val applicationUid:Boolean,val sameUser:Boolean,val systemApp:Boolean)
    enum class Unavailable { NoTrust, UnsupportedPlatform, MissingOrInvisible, Unverified }
    sealed interface Result {
        data class Blocked(val reason:Unavailable):Result
        data class IdentityAccepted(val identity:Identity):Result
    }
    // Only a separately reviewed, signed host distribution may provision the pin.
    val productionTrust:Trust? = null
    fun inspect(trust:Trust?,sdk:Int,clientUid:Int,read:(Trust)->Observed?):Result {
        fun blocked(reason:Unavailable)=Result.Blocked(reason)
        val t=trust ?: return blocked(Unavailable.NoTrust)
        if (sdk<28) return blocked(Unavailable.UnsupportedPlatform)
        if (!sha.matches(t.sha256) || t.packageName.isBlank() || t.serviceClass.isBlank() ||
            t.minCode<=0 || t.maxCode<t.minCode || clientUid<=0) return blocked(Unavailable.Unverified)
        val o=try { read(t) } catch (_:Exception) { return blocked(Unavailable.Unverified) }
            ?: return blocked(Unavailable.MissingOrInvisible)
        if(o.packageName!=t.packageName || o.serviceClass!=t.serviceClass || o.uid<=0 || o.uid==clientUid ||
            o.versionCode !in t.minCode..t.maxCode || o.lastUpdateTime<=0 || o.currentSigners!=listOf(t.sha256) ||
            o.packagesForUid!=setOf(t.packageName) || o.sharedUserId!=null || !o.enabled || !o.exported ||
            o.bindPermission!=t.bindPermission || !o.applicationUid || !o.sameUser || o.systemApp) return blocked(Unavailable.Unverified)
        return Result.IdentityAccepted(Identity(o.packageName,o.serviceClass,o.uid,o.versionCode,o.lastUpdateTime,t.sha256))
    }
    fun stillSame(expected:Identity,actual:Result):Boolean =
        actual is Result.IdentityAccepted && actual.identity==expected
}
