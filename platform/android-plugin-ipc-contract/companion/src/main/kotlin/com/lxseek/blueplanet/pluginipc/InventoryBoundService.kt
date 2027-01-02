package com.lxseek.blueplanet.pluginipc

import android.app.Service
import android.content.Intent
import android.os.IBinder

/**
 * Optional same-module companion wrapper. No concrete service is in the
 * manifest. A reviewed separate fixture or product supplies its own service
 * class and pinned verified-store source, never untrusted Intent extras.
 */
internal abstract class InventoryBoundService : Service() {
    private var endpoint: InventoryEndpoint? = null
    protected abstract fun createPinnedEndpoint(): InventoryEndpoint
    final override fun onBind(intent: Intent?): IBinder? {
        if (intent?.component?.className != javaClass.name ||
            intent.component?.packageName != packageName) return null
        return endpoint ?: createPinnedEndpoint().also { endpoint = it }
    }
    final override fun onDestroy() {
        endpoint?.close()
        endpoint = null
        super.onDestroy()
    }
}
