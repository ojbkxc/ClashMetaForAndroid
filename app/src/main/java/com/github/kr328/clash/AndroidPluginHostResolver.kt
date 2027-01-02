package com.github.kr328.clash

import android.content.ComponentName
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.Build
import android.os.Process
import android.os.UserHandle
import android.annotation.TargetApi
import java.security.MessageDigest

/** Read-only platform adapter, intentionally no bind/install/network/runtime. */
internal object AndroidPluginHostResolver {
    fun inspectProduction(context:Context):PluginHostAdmission.Result =
        inspect(context,PluginHostAdmission.productionTrust)
    internal fun inspect(context:Context,trust:PluginHostAdmission.Trust?):PluginHostAdmission.Result =
        PluginHostAdmission.inspect(trust,Build.VERSION.SDK_INT,context.applicationInfo.uid) { t ->
            if(Build.VERSION.SDK_INT<28) null else read28(context.packageManager,t)
        }
    @TargetApi(28)
    @Suppress("DEPRECATION")
    private fun read28(pm:PackageManager,t:PluginHostAdmission.Trust):PluginHostAdmission.Observed? {
        val info=try { pm.getPackageInfo(t.packageName,PackageManager.GET_SIGNING_CERTIFICATES) }
            catch (_:PackageManager.NameNotFoundException) { return null }
        val service=try { pm.getServiceInfo(ComponentName(t.packageName,t.serviceClass),0) }
            catch (_:PackageManager.NameNotFoundException) { return null }
        val app=info.applicationInfo ?: return null
        val serviceApp=service.applicationInfo ?: return null
        val signing=info.signingInfo ?: return null
        // The current contents signer is authoritative, not a historical signer alone.
        val current=signing.apkContentsSigners ?: return null
        if(signing.hasMultipleSigners() || current.size!=1 || info.packageName!=service.packageName ||
            app.uid!=serviceApp.uid || app.packageName!=info.packageName || serviceApp.packageName!=info.packageName ||
            (app.flags and ApplicationInfo.FLAG_SUSPENDED) != 0) return null
        val signer=current.map { sig -> MessageDigest.getInstance("SHA-256").digest(sig.toByteArray())
            .joinToString("") { b -> (b.toInt() and 255).toString(16).padStart(2,'0') } }
        val packages=pm.getPackagesForUid(app.uid) ?: return null
        if(packages.size!=1) return null
        val systemApp=(app.flags and (ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP)) != 0
        return PluginHostAdmission.Observed(info.packageName,service.name,app.uid,info.longVersionCode,
            info.lastUpdateTime,signer,packages.toSet(),info.sharedUserId,
            app.enabled && serviceApp.enabled && service.enabled,service.exported,service.permission,
            Process.isApplicationUid(app.uid),UserHandle.getUserHandleForUid(app.uid)==Process.myUserHandle(),systemApp)
    }
}
