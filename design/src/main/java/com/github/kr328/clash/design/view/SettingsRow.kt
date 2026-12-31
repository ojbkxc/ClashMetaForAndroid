package com.github.kr328.clash.design.view

import android.animation.ValueAnimator
import android.content.Context
import android.content.res.ColorStateList
import android.os.Build
import android.util.AttributeSet
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import androidx.core.view.ViewCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.databinding.ComponentSettingsRowBinding
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.resolveThemedColor

/** A single keyboard/touch target with optional body text and a directional affordance. */
class SettingsRow @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
    defStyleAttr: Int = 0,
) : FrameLayout(context, attrs, defStyleAttr) {
    private val binding = ComponentSettingsRowBinding.inflate(context.layoutInflater, this, true)

    var title: CharSequence?
        get() = binding.title.text
        set(value) {
            binding.title.text = value
        }

    var summary: CharSequence?
        get() = binding.hint.text
        set(value) {
            binding.hint.text = value
            binding.hint.visibility = if (value.isNullOrBlank()) View.GONE else View.VISIBLE
        }

    init {
        val attributes = context.obtainStyledAttributes(attrs, R.styleable.ActionLabel, defStyleAttr, 0)
        try {
            binding.icon.setImageDrawable(attributes.getDrawable(R.styleable.ActionLabel_icon))
            binding.icon.imageTintList = ColorStateList.valueOf(
                context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface),
            )
            title = attributes.getText(R.styleable.ActionLabel_text)
            summary = attributes.getText(R.styleable.ActionLabel_subtext)
        } finally {
            attributes.recycle()
        }
    }

    override fun getAccessibilityClassName(): CharSequence = Button::class.java.name

    fun setDisclosure(expanded: Boolean, animate: Boolean = false) {
        binding.chevron.setImageResource(R.drawable.ic_settings_disclosure)
        val targetRotation = if (expanded) 180f else 0f
        val animationsEnabled = Build.VERSION.SDK_INT < Build.VERSION_CODES.O || ValueAnimator.areAnimatorsEnabled()
        binding.chevron.animate().cancel()
        // Only animate the affordance. The content changes immediately, so the
        // expanded controls never become interactive before they are visible.
        if (animate && animationsEnabled && ViewCompat.isLaidOut(this)) {
            binding.chevron.animate().rotation(targetRotation).setDuration(160L).start()
        } else {
            binding.chevron.rotation = targetRotation
        }
        ViewCompat.setStateDescription(this, context.getString(
            if (expanded) R.string.local_purpose_section_expanded else R.string.local_purpose_section_collapsed
        ))
    }
}
