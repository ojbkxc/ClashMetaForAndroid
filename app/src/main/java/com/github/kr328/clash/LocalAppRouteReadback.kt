package com.github.kr328.clash

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import com.github.kr328.clash.design.model.LocalAppItem
import com.github.kr328.clash.design.model.LocalAppRoute
import com.github.kr328.clash.design.model.LocalAppRoutes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal fun parseLocalAppRoutes(raw: String): LocalAppRoutes? = runCatching {
    require(raw.length <= 1024 * 1024)
    val json = JSONObject(raw)
    val routes = json.getJSONArray("routes")
    val groups = json.getJSONArray("selectableGroups")
    require(routes.length() <= 4096 && groups.length() <= 4096)
    LocalAppRoutes(json.getString("profileId"), json.getString("revision"), json.getString("generation"),
        json.getString("status"),
        List(routes.length()) { i ->
            routes.getJSONObject(i).let {
                LocalAppRoute(it.getString("packageName"), it.getString("group"), it.getString("status"))
                    .also { route -> require(route.packageName.isNotBlank() && route.packageName.length <= 255 &&
                        route.group.isNotBlank() && route.group.length <= 256 &&
                        route.status in setOf("applied", "pending", "invalid", "inactive")) }
            }
        }, List(groups.length()) { groups.getString(it).also { name -> require(name.length in 1..256) } },
        json.getBoolean("canEdit"), json.getBoolean("canRestore")).also {
        require(it.status in setOf("ready", "inactive", "pending", "invalid", "failed", "unsupported"))
        require(it.profileId.length <= 64 && it.revision.length <= 64 && it.generation.length <= 128)
        require(it.routes.map(LocalAppRoute::packageName).distinct().size == it.routes.size)
        require(it.selectableGroups.distinct().size == it.selectableGroups.size)
        require((!it.canEdit && !it.canRestore) || it.profileId.isNotBlank() && it.revision.isNotBlank() && it.generation.isNotBlank())
    }
}.getOrNull()

internal suspend fun installedRouteApps(context: Context): List<LocalAppItem> = withContext(Dispatchers.IO) {
    val pm = context.packageManager
    pm.getInstalledPackages(PackageManager.GET_PERMISSIONS).asSequence()
        .filter { info -> info.packageName != context.packageName && info.requestedPermissions?.contains(Manifest.permission.INTERNET) == true }
        .mapNotNull { info ->
            val app = info.applicationInfo ?: return@mapNotNull null
            val uniquelyOwned = app.uid >= android.os.Process.FIRST_APPLICATION_UID &&
                runCatching { pm.getPackagesForUid(app.uid)?.singleOrNull() == info.packageName }.getOrDefault(false)
            LocalAppItem(info.packageName, runCatching { pm.getApplicationLabel(app).toString() }.getOrDefault(info.packageName),
                uniquelyOwned)
        }.distinctBy(LocalAppItem::packageName).sortedBy { it.label.lowercase() }.toList()
}
