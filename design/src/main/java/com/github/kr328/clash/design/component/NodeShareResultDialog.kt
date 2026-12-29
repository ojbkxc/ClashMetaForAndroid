package com.github.kr328.clash.design.component

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Build
import android.os.PersistableBundle
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.util.limitReadableWidth
import androidx.core.widget.NestedScrollView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.NodeShareUri
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/** Sensitive result lives only for this secure dialog, never in preferences, files or logs. */
internal class NodeShareResultDialog(
    private val context: Context,
    value: String,
    private val subscription: Boolean = false,
    private val onDismiss: () -> Unit,
) {
    private val title = if (subscription) R.string.subscription_share_title else R.string.node_share_title
    private var uri: String? = value.takeIf {
        if (subscription) NodeShareQrEncoder.validSubscription(it) else NodeShareUri.valid(it)
    }
    private val scope = MainScope()
    private val density = context.resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).roundToInt()
    private var bitmap: Bitmap? = null

    private val image = ImageView(context).apply {
        setBackgroundColor(Color.WHITE)
        scaleType = ImageView.ScaleType.FIT_CENTER
        contentDescription = context.getString(R.string.node_share_qr_description)
        visibility = View.GONE
    }
    private val qrButton: Button = actionButton(R.string.node_share_qr) { revealQr() }
    private val body: LinearLayout = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        setPaddingRelative(dp(20), dp(8), dp(20), dp(12))
        addView(TextView(context).apply {
            text = context.getString(title)
            textSize = 20f
            setTypeface(null, android.graphics.Typeface.BOLD)
            setPaddingRelative(dp(4),dp(6),dp(4),dp(6))
        }, LinearLayout.LayoutParams(-1,-2))
        addView(TextView(context).apply {
            text = context.getString(if (subscription) R.string.subscription_share_note else R.string.node_share_result_note)
            setPaddingRelative(dp(4), dp(8), dp(4), dp(8))
        })
        val width = minOf(context.resources.displayMetrics.widthPixels - dp(64),
            context.resources.displayMetrics.heightPixels - dp(120)).coerceIn(dp(120), dp(320))
        addView(image, LinearLayout.LayoutParams(width, width))
        addView(actionButton(R.string.node_share_copy) { copyLink() })
        addView(qrButton)
        addView(actionButton(R.string.node_share_system) { shareLink() })
        addView(actionButton(android.R.string.ok) { dismiss() })
    }
    private val activity = context as? AppCompatActivity
    private val observer: DefaultLifecycleObserver = object : DefaultLifecycleObserver {
        override fun onStop(owner: LifecycleOwner) { dismiss() }
    }
    private val dialog: AppBottomSheetDialog = AppBottomSheetDialog(context).apply {
            val scroll = NestedScrollView(context).apply { addView(body) }
            body.limitReadableWidth()
            setContentView(scroll)
            setOnDismissListener {
                activity?.lifecycle?.removeObserver(observer)
                uri = null
                scope.cancel()
                image.setImageDrawable(null)
                bitmap?.recycle()
                bitmap = null
                onDismiss()
            }
        }

    private fun actionButton(text: Int, action: () -> Unit) = Button(context).apply {
        setText(text)
        isAllCaps = false
        minimumHeight = dp(48)
        layoutParams = LinearLayout.LayoutParams(-1,-2)
        setOnClickListener { action() }
    }

    fun show(): Boolean {
        if (uri == null) return false
        activity?.lifecycle?.addObserver(observer)
        return try {
            dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            dialog.show()
            dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            true
        } catch (_: Exception) {
            activity?.lifecycle?.removeObserver(observer)
            uri = null
            scope.cancel()
            onDismiss()
            false
        }
    }

    fun dismiss(): Unit { dialog.dismiss() }

    private fun copyLink() {
        val value = uri ?: return
        try {
            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
            val data = ClipData.newPlainText(context.getString(title), value)
            if (Build.VERSION.SDK_INT >= 24) {
                data.description.extras = PersistableBundle().apply {
                    // Same key on older Android and Android 13+, suppress clipboard preview.
                    putBoolean("android.content.extra.IS_SENSITIVE", true)
                }
            }
            clipboard.setPrimaryClip(data)
            Toast.makeText(context, R.string.node_share_copied, Toast.LENGTH_SHORT).show()
        } catch (_: Exception) {
            Toast.makeText(context, R.string.node_share_action_failed, Toast.LENGTH_SHORT).show()
        }
    }

    private fun shareLink() {
        val value = uri ?: return
        try {
            // Only an explicit button opens the Android chooser; no recipient is chosen by the app.
            val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, value)
            context.startActivity(Intent.createChooser(send, context.getString(title)))
            dismiss()
        } catch (_: Exception) {
            Toast.makeText(context, R.string.node_share_action_failed, Toast.LENGTH_SHORT).show()
        }
    }

    private fun revealQr() {
        val value = uri ?: return
        qrButton.isEnabled = false
        scope.launch {
            val pixels = withContext(Dispatchers.Default) {
                if (subscription) NodeShareQrEncoder.encodeSubscription(value) else NodeShareQrEncoder.encode(value)
            }
            if (!dialog.isShowing || uri == null) {
                pixels?.argb?.fill(0)
                return@launch
            }
            if (pixels == null) {
                qrButton.isEnabled = true
                Toast.makeText(context, R.string.node_share_qr_failed, Toast.LENGTH_LONG).show()
            } else {
                val result = runCatching {
                    Bitmap.createBitmap(pixels.argb, pixels.width, pixels.height, Bitmap.Config.ARGB_8888)
                }.getOrNull()
                pixels.argb.fill(0)
                if (result == null) {
                    qrButton.isEnabled = true
                    Toast.makeText(context, R.string.node_share_qr_failed, Toast.LENGTH_LONG).show()
                } else {
                    bitmap = result
                    image.setImageBitmap(bitmap)
                    image.visibility = View.VISIBLE
                    qrButton.visibility = View.GONE
                }
            }
        }
    }
}

/** Share only an explicitly confirmed subscription URL; node actions use the same sheet. */
object SubscriptionShareDialog {
    fun show(context: AppCompatActivity, url: String, onDismiss: () -> Unit = {}): Boolean {
        if (!NodeShareQrEncoder.validSubscription(url) || context.isFinishing || context.isDestroyed) return false
        return NodeShareResultDialog(context, url, subscription = true, onDismiss = onDismiss).show()
    }
}
