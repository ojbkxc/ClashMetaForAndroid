package com.github.kr328.clash

import android.app.ActivityManager
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.view.View
import androidx.activity.result.contract.ActivityResultContract
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.getSystemService
import com.github.kr328.clash.common.compat.isAllowForceDarkCompat
import com.github.kr328.clash.common.compat.isLightNavigationBarCompat
import com.github.kr328.clash.common.compat.isLightStatusBarsCompat
import com.github.kr328.clash.common.compat.isSystemBarsTranslucentCompat
import com.github.kr328.clash.core.bridge.ClashException
import com.github.kr328.clash.design.Design
import com.github.kr328.clash.design.model.DarkMode
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.ui.DayNight
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.service.RustVpnStartIssue
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.util.resolveThemedBoolean
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.showExceptionToast
import com.github.kr328.clash.remote.Broadcasts
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.util.ActivityResultLifecycle
import com.github.kr328.clash.util.ApplicationObserver
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import java.util.*
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine
import com.github.kr328.clash.design.R

abstract class BaseActivity<D : Design<*>> : AppCompatActivity(),
    CoroutineScope by MainScope(),
    Broadcasts.Observer {
    
    protected val uiStore by lazy { UiStore(this) }
    protected val events = Channel<Event>(Channel.UNLIMITED)
    protected var activityStarted: Boolean = false
    protected val clashRunning: Boolean
        get() = Remote.broadcasts.clashRunning
    protected var design: D? = null
        set(value) {
            field = value
            if (value != null) {
                setContentView(value.root)
            } else {
                setContentView(View(this))
            }
        }

    private var defer: suspend () -> Unit = {}
    private var deferRunning = false
    private var dayNight: DayNight = DayNight.Day

    protected abstract suspend fun main()

    fun defer(operation: suspend () -> Unit) {
        this.defer = operation
    }

    suspend fun <I, O> startActivityForResult(
        contracts: ActivityResultContract<I, O>,
        input: I,
    ): O = withContext(Dispatchers.Main) {
        // This suspended operation is intentionally not restored. A new activity
        // must not consume an old permission/document result under a recycled key.
        val requestKey = UUID.randomUUID().toString()

        ActivityResultLifecycle().use { lifecycle, start ->
            suspendCancellableCoroutine { c ->
                val launcher = activityResultRegistry.register(requestKey, lifecycle, contracts) {
                    if (c.isActive) c.resume(it)
                }
                // A result racing cancellation cannot resume a destroyed activity.
                // The synthetic lifecycle unregisters in use's noncancellable finally.
                if (c.isActive) {
                    start()
                    if (c.isActive) launcher.launch(input)
                }
            }
        }
    }

    suspend fun setContentDesign(design: D) {
        suspendCoroutine<Unit> {
            window.decorView.post {
                this.design = design
                it.resume(Unit)
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applyDayNight()

        // Apply excludeFromRecents setting to all app tasks.
        checkNotNull(getSystemService<ActivityManager>()).appTasks.forEach { task ->
            task.setExcludeFromRecents(uiStore.hideFromRecents)
        }

        launch {
            main()
        }
    }

    override fun onStart() {
        super.onStart()
        activityStarted = true
        Remote.broadcasts.addObserver(this)
        events.trySend(Event.ActivityStart)
    }

    override fun onStop() {
        super.onStop()
        activityStarted = false
        Remote.broadcasts.removeObserver(this)
        events.trySend(Event.ActivityStop)
    }

    override fun onDestroy() {
        design?.cancel()
        cancel()
        super.onDestroy()
    }

    override fun finish() {
        if (deferRunning) return
        deferRunning = true

        launch {
            try {
                defer()
            } finally {
                withContext(NonCancellable) {
                    super.finish()
                }
            }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)

        if (queryDayNight(newConfig) != dayNight) {
            ApplicationObserver.createdActivities.forEach {
                it.recreate()
            }
        }
    }

    open fun shouldDisplayHomeAsUpEnabled(): Boolean {
        return true
    }

    override fun onSupportNavigateUp(): Boolean {
        onBackPressedDispatcher.onBackPressed()
        return true
    }

    override fun onProfileChanged() {
        events.trySend(Event.ProfileChanged)
    }

    override fun onProfileUpdateCompleted(uuid: UUID?) {
        events.trySend(Event.ProfileUpdateCompleted)
    }

    override fun onProfileUpdateFailed(uuid: UUID?, reason: String?) {
        events.trySend(Event.ProfileUpdateFailed)
    }

    override fun onProfileLoaded() {
        events.trySend(Event.ProfileLoaded)
    }

    override fun onServiceRecreated() {
        events.trySend(Event.ServiceRecreated)
    }

    override fun onStarted() {
        events.trySend(Event.ClashStart)
    }

    override fun onStopped(cause: String?) {
        events.trySend(Event.ClashStop)

        if (cause != null && activityStarted) {
            launch {
                if (RustVpnStartIssue.isNetworkSettings(BuildConfig.CORE_ENGINE, cause)) {
                    val current = design ?: return@launch
                    if (!activityStarted || isFinishing || isDestroyed || clashRunning) return@launch
                    current.showToast(DesignR.string.rust_network_start_blocked, ToastDuration.Long) {
                        if (this@BaseActivity !is NetworkSettingsActivity) setAction(DesignR.string.network) {
                            // The failure may outlive the visible window or a
                            // newer connection. Only navigate on a valid tap;
                            // the repair itself remains a separate confirmation.
                            if (activityStarted && !isFinishing && !isDestroyed && !clashRunning && design === current)
                                startActivity(Intent(this@BaseActivity, NetworkSettingsActivity::class.java))
                        }
                    }
                } else if (BuildConfig.CORE_ENGINE == "rust") {
                    val current = design ?: return@launch
                    if (!activityStarted || isFinishing || isDestroyed || clashRunning) return@launch
                    val safeReason = RustVpnStartIssue.safeReason(cause)
                    val profileIssue = RustVpnStartIssue.classify(BuildConfig.CORE_ENGINE, cause) ==
                        RustVpnStartIssue.Kind.Profile
                    val message = when (safeReason) {
                        RustVpnStartIssue.PROFILE_MISSING -> getString(DesignR.string.home_rust_profile_missing)
                        RustVpnStartIssue.PROFILE_SELECTION -> getString(DesignR.string.home_rust_profile_selection)
                        RustVpnStartIssue.PROFILE_RELOAD -> getString(DesignR.string.home_rust_profile_reload)
                        RustVpnStartIssue.RUNTIME -> getString(DesignR.string.home_rust_runtime_failed)
                        else -> com.github.kr328.clash.service.SubscriptionFailure.message(
                            this@BaseActivity, IllegalStateException(safeReason))
                    }
                    current.showToast(message, ToastDuration.Long) {
                        if (profileIssue && this@BaseActivity !is ProfilesActivity) setAction(DesignR.string.profiles) {
                            if (activityStarted && !isFinishing && !isDestroyed && !clashRunning && design === current)
                                startActivity(Intent(this@BaseActivity, ProfilesActivity::class.java))
                        }
                    }
                } else {
                    design?.showExceptionToast(ClashException(cause))
                }
            }
        }
    }

    private fun queryDayNight(config: Configuration = resources.configuration): DayNight {
        return when (uiStore.darkMode) {
            DarkMode.Auto -> if (config.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES) DayNight.Night else DayNight.Day
            DarkMode.ForceLight -> DayNight.Day
            DarkMode.ForceDark -> DayNight.Night
        }
    }

    private fun applyDayNight(config: Configuration = resources.configuration) {
        val dayNight = queryDayNight(config)
        when (dayNight) {
            DayNight.Night -> theme.applyStyle(R.style.AppThemeDark, true)
            DayNight.Day -> theme.applyStyle(R.style.AppThemeLight, true)
        }

        window.isAllowForceDarkCompat = false
        window.isSystemBarsTranslucentCompat = true
        
        window.statusBarColor = resolveThemedColor(android.R.attr.statusBarColor)
        window.navigationBarColor = resolveThemedColor(android.R.attr.navigationBarColor)

        if (Build.VERSION.SDK_INT >= 23) {
            window.isLightStatusBarsCompat = resolveThemedBoolean(android.R.attr.windowLightStatusBar)
        }

        if (Build.VERSION.SDK_INT >= 27) {
            window.isLightNavigationBarCompat = resolveThemedBoolean(android.R.attr.windowLightNavigationBar)
        }

        this.dayNight = dayNight
    }

    enum class Event {
        ServiceRecreated,
        ActivityStart,
        ActivityStop,
        ClashStop,
        ClashStart,
        ProfileLoaded,
        ProfileChanged,
        ProfileUpdateCompleted,
        ProfileUpdateFailed,
        V2BoardLoginChanged,
    }
}
