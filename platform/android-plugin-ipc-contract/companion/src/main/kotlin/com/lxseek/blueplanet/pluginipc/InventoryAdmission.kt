package com.lxseek.blueplanet.pluginipc

import android.content.Context
import android.content.pm.PackageManager
import android.os.Binder
import android.os.Process
import android.os.UserHandle
import java.security.MessageDigest

/** Build-time admission policy. Never use an Intent or client-supplied pin. */
internal class InventoryAdmission(
    private val context: Context,
    private val packageName: String,
    private val signerSha256: String
) {
    data class Identity(val uid: Int, val version: Long, val updated: Long)
    init {
        require(packageName.isNotBlank())
        require(signerSha256.matches(Regex("[0-9a-f]{64}")))
    }
    fun current(): Identity? = try {
        val uid = Binder.getCallingUid()
        val pm = context.packageManager
        if (uid == Process.myUid() || UserHandle.getUserHandleForUid(uid) != Process.myUserHandle()) null
        else if (pm.getPackagesForUid(uid)?.toList() != listOf(packageName)) null
        else {
            @Suppress("DEPRECATION")
            val pi = pm.getPackageInfo(packageName, PackageManager.GET_SIGNING_CERTIFICATES)
            val signing = pi.signingInfo
            val certs = signing?.apkContentsSigners
            if (pi.packageName != packageName || pi.applicationInfo?.uid != uid ||
                signing == null || signing.hasMultipleSigners() || certs?.size != 1) null
            else {
                val sha = MessageDigest.getInstance("SHA-256").digest(certs[0].toByteArray())
                    .joinToString("") { "%02x".format(it.toInt() and 255) }
                if (sha != signerSha256 || pi.longVersionCode <= 0 || pi.lastUpdateTime <= 0) null
                else Identity(uid, pi.longVersionCode, pi.lastUpdateTime)
            }
        }
    } catch (_: PackageManager.NameNotFoundException) { null }
      catch (_: SecurityException) { null }
      catch (_: IllegalArgumentException) { null }
}
