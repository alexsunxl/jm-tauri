package com.aa.jm

import android.app.Activity
import android.graphics.Color
import androidx.core.view.WindowCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class SetBarsArgs {
  var dark: Boolean = false
}

@TauriPlugin
class AppearancePlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun setBars(invoke: Invoke) {
    val dark = invoke.parseArgs(SetBarsArgs::class.java).dark
    activity.runOnUiThread {
      try {
        val window = activity.window
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        bars.isAppearanceLightStatusBars = !dark
        bars.isAppearanceLightNavigationBars = !dark
        window.decorView.setBackgroundColor(if (dark) Color.rgb(16, 16, 19) else Color.rgb(244, 244, 245))
        invoke.resolve()
      } catch (error: Exception) {
        invoke.reject(error.message ?: "could not set system bar appearance")
      }
    }
  }
}
