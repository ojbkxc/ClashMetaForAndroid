package com.github.kr328.clash.design

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.DialogInterface
import android.text.Layout
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.view.View
import androidx.core.content.getSystemService
import androidx.recyclerview.widget.LinearLayoutManager
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.common.log.LogPrivacy
import com.github.kr328.clash.common.log.DiagnosticJournal
import com.github.kr328.clash.design.adapter.LogMessageAdapter
import com.github.kr328.clash.design.databinding.DesignLogcatBinding
import com.github.kr328.clash.design.model.DiagnosticControlsGeometry
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.util.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.ceil
import kotlin.math.roundToInt

class LogcatDesign(
    context: Context,
    private val streaming: Boolean,
    private val diagnostic: Boolean = false,
) : Design<LogcatDesign.Request>(context) {
    enum class Request {
        Close, Delete, Export, ShareReport, SyncDetails, ClearAll
    }

    enum class CaptureStatus { NotReady, Connecting, Live, Unavailable }

    private var captureStatus: CaptureStatus? = null

    fun setCaptureStatus(status: CaptureStatus) {
        if (!diagnostic || captureStatus == status) return
        captureStatus = status
        binding.captureStatus.setText(when (status) {
            CaptureStatus.NotReady -> R.string.diag_core_not_ready
            CaptureStatus.Connecting -> R.string.diag_core_connecting
            CaptureStatus.Live -> R.string.diag_core_live
            CaptureStatus.Unavailable -> R.string.diag_core_unavailable
        })
        // Color reflects capture state only; it does not assert proxy reachability.
        binding.captureStatus.setTextColor(context.resolveThemedColor(when (status) {
            CaptureStatus.Live -> R.attr.colorStatusSuccess
            CaptureStatus.Unavailable -> R.attr.colorStatusWarning
            else -> R.attr.colorTextSecondary
        }))
    }

    private val binding = DesignLogcatBinding
        .inflate(context.layoutInflater, context.root, false)
    private val adapter = LogMessageAdapter(context) {
        launch {
            val data = ClipData.newPlainText("log_message", LogPrivacy.redact(it.message))

            context.getSystemService<ClipboardManager>()?.setPrimaryClip(data)

            showToast(R.string.copied, ToastDuration.Short)
        }
    }

    private var latest = emptyList<LogMessage>()
    private var paused = false
    private var frozen = emptyList<LogMessage>()
    private var search = ""
    private var errorsOnly = false
    private var sourceFilter: DiagnosticJournal.Source? = null

    private var requestedRows: List<LogMessage> = emptyList()
    private var displaySequence = 0L
    private var userScrollSequence = 0L

    private fun renderMessages() {
        val source = if (paused) frozen else latest
        val rows = source.filter {
            (!errorsOnly || it.level == LogMessage.Level.Warning || it.level == LogMessage.Level.Error) &&
                (search.isBlank() || it.message.contains(search, ignoreCase = true)) &&
                (sourceFilter == null || it.message.startsWith("[${sourceFilter?.name}]"))
        }
        // Expose the current view state without displaying potentially sensitive search text.
        val badges = listOfNotNull(
            context.getString(R.string.log_display_paused).takeIf { paused },
            context.getString(R.string.log_search_active).takeIf { search.isNotBlank() },
            context.getString(R.string.log_errors_only).takeIf { errorsOnly },
            sourceFilter?.let { "${context.getString(R.string.diag_source_filter)}: ${it.name}" },
        )
        binding.logFilterStatus.text = badges.joinToString(" · ")
        binding.logFilterStatus.visibility = if (badges.isEmpty()) View.GONE else View.VISIBLE
        binding.emptyLog.setText(if (source.isEmpty()) R.string.pg_log_empty else R.string.log_no_match)
        if (requestedRows == rows) {
            // A state-only change may alter the empty copy without changing the visible list.
            binding.emptyLog.visibility = if (adapter.messages.isEmpty()) View.VISIBLE else View.GONE
            return
        }
        requestedRows = rows
        val request = ++displaySequence
        val userSequence = userScrollSequence
        val wasAtEnd = !binding.recyclerList.canScrollVertically(1) &&
            binding.recyclerList.scrollState == RecyclerView.SCROLL_STATE_IDLE
        // ListAdapter computes diffs off main and cancels stale diffs. An empty submit clears
        // immediately; no stale row can appear after a successful Clear All.
        adapter.submitList(rows.takeIf { it.isNotEmpty() }) {
            if (request != displaySequence) return@submitList
            binding.emptyLog.visibility = if (rows.isEmpty()) View.VISIBLE else View.GONE
            if (streaming && rows.isNotEmpty() && wasAtEnd && userSequence == userScrollSequence &&
                binding.recyclerList.scrollState == RecyclerView.SCROLL_STATE_IDLE) {
                binding.recyclerList.scrollToPosition(rows.lastIndex)
            }
        }
    }

    private fun confirmClearAll() {
        com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
            .setTitle(R.string.diag_clear_all)
            .setMessage(R.string.diag_clear_confirm)
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.clear) { _, _ -> requests.trySend(Request.ClearAll) }
            .show().getButton(DialogInterface.BUTTON_POSITIVE)
            ?.setTextColor(context.resolveThemedColor(R.attr.colorStatusError))
    }

    private fun layoutDiagnosticActions() {
        val actions = binding.diagnosticActions
        val available = actions.width - actions.paddingStart - actions.paddingEnd
        if (available <= 0) return

        val gap = (8 * context.resources.displayMetrics.density).roundToInt()
        fun requiredWidth(button: TextView): Int =
            ceil(Layout.getDesiredWidth(button.text, button.paint)).toInt() +
                button.compoundPaddingStart + button.compoundPaddingEnd
        val stack = DiagnosticControlsGeometry.stackActions(
            available, requiredWidth(binding.exportAllLogs), requiredWidth(binding.clearAllLogs), gap,
        )
        val orientation = if (stack) LinearLayout.VERTICAL else LinearLayout.HORIZONTAL
        if (actions.orientation == orientation) return
        actions.orientation = orientation
        listOf(binding.exportAllLogs, binding.clearAllLogs).forEachIndexed { index, button ->
            button.layoutParams = LinearLayout.LayoutParams(
                if (stack) LinearLayout.LayoutParams.MATCH_PARENT else 0,
                LinearLayout.LayoutParams.WRAP_CONTENT,
                if (stack) 0f else 1f,
            ).apply {
                if (index == 0) {
                    if (stack) bottomMargin = gap / 2 else marginEnd = gap
                }
            }
        }
    }

    suspend fun patchMessages(messages: List<LogMessage>, removed: Int, appended: Int) {
        withContext(Dispatchers.Main) {
            latest = messages
            if (!paused) renderMessages()
        }
    }

    suspend fun resetAfterClear() = withContext(Dispatchers.Main.immediate) {
        latest = emptyList()
        frozen = emptyList()
        paused = false
        renderMessages()
    }

    override val root: View
        get() = binding.root

    init {
        binding.self = this
        binding.streaming = streaming
        binding.captureStatus.visibility = if (diagnostic) View.VISIBLE else View.GONE
        binding.diagnosticActions.visibility = if (diagnostic) View.VISIBLE else View.GONE
        if (diagnostic) {
            setCaptureStatus(CaptureStatus.NotReady)
            binding.diagnosticActions.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
                layoutDiagnosticActions()
            }
        }
        binding.diagnosticControlsContent.limitReadableWidth()
        binding.recyclerList.limitReadableWidth()
        binding.exportAllLogs.setOnClickListener { requests.trySend(Request.Export) }
        binding.clearAllLogs.setOnClickListener { confirmClearAll() }
        binding.logMore.setOnClickListener { anchor ->
            androidx.appcompat.widget.PopupMenu(context, anchor).apply {
                if (streaming) menu.add(if (paused) R.string.log_resume else R.string.log_pause).setOnMenuItemClickListener {
                    if (!paused) frozen = latest
                    paused = !paused
                    renderMessages()
                    true
                }
                menu.add(R.string.log_search).setOnMenuItemClickListener {
                    val field = android.widget.EditText(context).apply {
                        setSingleLine(true)
                        if (diagnostic) setHint(R.string.diag_search_hint)
                        setText(search)
                        setSelection(text?.length ?: 0)
                    }
                    val gutter = (20 * context.resources.displayMetrics.density).roundToInt()
                    val content = FrameLayout(context).apply {
                        setPaddingRelative(gutter, gutter / 5, gutter, 0)
                        addView(field, FrameLayout.LayoutParams(
                            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT,
                        ))
                    }
                    com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
                        .setTitle(R.string.log_search).setView(content)
                        .setNegativeButton(R.string.cancel, null)
                        .setNeutralButton(R.string.clear) { _, _ -> search = ""; renderMessages() }
                        .setPositiveButton(android.R.string.ok) { _, _ -> search = field.text.toString(); renderMessages() }
                        .show()
                    true
                }
                menu.add(R.string.log_errors_only).apply {
                    isCheckable = true
                    isChecked = errorsOnly
                }.setOnMenuItemClickListener {
                    errorsOnly = !errorsOnly
                    renderMessages()
                    true
                }
                menu.add(R.string.log_copy_visible).setOnMenuItemClickListener {
                    val lines = adapter.messages.takeLast(512).joinToString("\n") {
                        "${it.level}: ${LogPrivacy.redact(it.message)}"
                    }.takeLast(80_000)
                    context.getSystemService<ClipboardManager>()?.setPrimaryClip(ClipData.newPlainText("logs", lines))
                    launch { showToast(R.string.copied, ToastDuration.Short) }
                    true
                }
                if (diagnostic) {
                    menu.add(R.string.diag_sync_details).setOnMenuItemClickListener {
                        requests.trySend(Request.SyncDetails)
                        true
                    }
                    menu.add(R.string.diag_source_filter).setOnMenuItemClickListener {
                        val sources = DiagnosticJournal.Source.entries
                        val choices = listOf(context.getString(R.string.diag_source_all)) + sources.map { it.name }
                        val selected = sourceFilter?.let { sources.indexOf(it) + 1 } ?: 0
                        com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
                            .setTitle(R.string.diag_source_filter)
                            .setSingleChoiceItems(choices.toTypedArray(), selected) { dialog, position ->
                                sourceFilter = sources.getOrNull(position - 1)
                                renderMessages()
                                dialog.dismiss()
                            }.setNegativeButton(R.string.cancel, null).show()
                        true
                    }
                    menu.add(R.string.diag_share_file).setOnMenuItemClickListener {
                        requests.trySend(Request.ShareReport)
                        true
                    }
                    menu.add(android.R.string.cancel).setOnMenuItemClickListener {
                        requests.trySend(Request.Close)
                        true
                    }
                } else if (streaming) menu.add(R.string.pg_stop_live).setOnMenuItemClickListener {
                    requests.trySend(Request.Close)
                    true
                } else {
                    menu.add(R.string.export).setOnMenuItemClickListener {
                        requests.trySend(Request.Export)
                        true
                    }
                    menu.add(R.string.delete).setOnMenuItemClickListener {
                        com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
                            .setMessage(R.string.pg_delete_saved)
                            .setNegativeButton(R.string.cancel, null)
                            .setPositiveButton(R.string.delete) { _, _ -> requests.trySend(Request.Delete) }
                            .show().getButton(DialogInterface.BUTTON_POSITIVE)
                            ?.setTextColor(context.resolveThemedColor(R.attr.colorStatusError))
                        true
                    }
                }
            }.show()
        }

        binding.activityBarLayout.applyFrom(context)

        binding.recyclerList.bindAppBarElevation(binding.activityBarLayout)

        binding.recyclerList.layoutManager = LinearLayoutManager(context)
        binding.recyclerList.adapter = adapter
        binding.recyclerList.itemAnimator = null
        binding.recyclerList.addOnScrollListener(object : RecyclerView.OnScrollListener() {
            override fun onScrollStateChanged(recyclerView: RecyclerView, newState: Int) {
                if (newState != RecyclerView.SCROLL_STATE_IDLE) userScrollSequence++
            }
        })
        binding.recyclerList.usePeripheralDividers()
        binding.emptyLog.visibility = View.VISIBLE
    }
}