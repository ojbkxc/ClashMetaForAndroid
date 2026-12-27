package com.github.kr328.clash.v2board

import android.content.Context
import java.io.File
import java.util.Properties

object ConfigManager {
    private lateinit var properties: Properties
    private var initialized = false

    private const val DEFAULT_SERVER_URL = "https://jc.lxseek.com"
    private const val DEFAULT_DOMAINS = "https://jc.lxseek.com,https://go.lxkjzh.top,https://cdn.lxkjzh.top"
    private const val DEFAULT_SYNC_INTERVAL = "1440"
    private const val DEFAULT_APP_NAME = "蓝星网络"

    fun init(context: Context, server: String, domains: String, interval: Long, appName: String, apiBindings: String = PanelEndpoints.DEFAULT_BINDINGS) {
        properties = Properties().apply {
            if (server.isNotBlank()) setProperty("v2board.server.url", server)
            if (domains.isNotBlank()) setProperty("v2board.server.domains", domains)
            setProperty("v2board.sync.interval", interval.toString())
            setProperty("v2board.server.api_map", apiBindings)
            if (appName.isNotBlank()) setProperty("v2board.app.name", appName)
        }

        try {
            val envFile = File(context.filesDir, ".env")
            if (envFile.exists()) {
                envFile.bufferedReader().useLines { lines ->
                    lines.forEach { line ->
                        if (line.isNotBlank() && !line.startsWith("#")) {
                            val parts = line.split("=", limit = 2)
                            if (parts.size == 2) {
                                val key = parts[0].trim()
                                var value = parts[1].trim()
                                when (key) {
                                    "V2BOARD_SERVER_URL" -> {
                                        if (!value.startsWith("http://") && !value.startsWith("https://")) {
                                            value = "https://$value"
                                        }
                                        properties.setProperty("v2board.server.url", value)
                                    }
                                    "V2BOARD_SERVER_DOMAINS" -> {
                                        value = value.split(",").map { domain ->
                                            val trimmed = domain.trim()
                                            if (trimmed.isNotBlank() && !trimmed.startsWith("http://") && !trimmed.startsWith("https://")) {
                                                "https://$trimmed"
                                            } else {
                                                trimmed
                                            }
                                        }.joinToString(",")
                                        properties.setProperty("v2board.server.domains", value)
                                    }
                                    "V2BOARD_API_MAP" -> properties.setProperty("v2board.server.api_map", value)
                                    "V2BOARD_SYNC_INTERVAL" -> properties.setProperty("v2board.sync.interval", value)
                                    "V2BOARD_APP_NAME" -> properties.setProperty("v2board.app.name", value)
                                }
                            }
                        }
                    }
                }
            }
        } catch (e: Exception) {
            // .env file not found or error reading, ignore
        }
        
        PanelEndpoints.configure(properties.getProperty("v2board.server.api_map", PanelEndpoints.DEFAULT_BINDINGS))
        initialized = true
    }

    fun getServerUrl(): String = PanelOrigin.configuredBase(
        if (initialized) properties.getProperty("v2board.server.url", DEFAULT_SERVER_URL) else DEFAULT_SERVER_URL,
    ).orEmpty()
    fun getDomains(): List<String> = (if (initialized) properties.getProperty("v2board.server.domains", DEFAULT_DOMAINS) else DEFAULT_DOMAINS)
        .split(",")
        .mapNotNull { PanelOrigin.configuredBase(it.trim()) }
        .distinct()
    fun getSyncIntervalMinutes(): Long = (if (initialized) properties.getProperty("v2board.sync.interval", DEFAULT_SYNC_INTERVAL) else DEFAULT_SYNC_INTERVAL).toLongOrNull() ?: 1440L
    fun getAppName(): String = if (initialized) properties.getProperty("v2board.app.name", DEFAULT_APP_NAME) else DEFAULT_APP_NAME
}
