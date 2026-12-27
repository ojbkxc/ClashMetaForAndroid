package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import com.github.kr328.clash.common.compat.versionCodeCompat
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.design.AppCrashedDesign
import com.github.kr328.clash.log.DiagnosticEventText
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext

class AppCrashedActivity : BaseActivity<AppCrashedDesign>() {
    override suspend fun main() {
        D.record(D.Source.CRASH, D.Event.CRASH_DETECTED, D.Level.ERROR)
        val design = AppCrashedDesign(this)

        setContentDesign(design)

        val packageInfo = withContext(Dispatchers.IO) {
            packageManager.getPackageInfo(packageName, 0)
        }

        Log.i("App version: versionName = ${packageInfo.versionName} versionCode = ${packageInfo.versionCodeCompat}")

        val logs = withContext(Dispatchers.IO) {
            D.snapshot().takeLast(100).joinToString("\n") { entry ->
                "${java.util.Date(entry.time)} ${entry.level} ${DiagnosticEventText.describe(entry)}"
            }
        }

        design.setAppLogs(logs)

        while (isActive) {
            events.receive()
        }
    }
}