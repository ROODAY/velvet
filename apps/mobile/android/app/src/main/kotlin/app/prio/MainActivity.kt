package app.prio

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    private var tzChannel: MethodChannel? = null

    private val tzReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            tzChannel?.invokeMethod("changed", null)
        }
    }
    private var tzRegistered = false

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        tzChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "app.prio/tz").also {
            it.setMethodCallHandler { call, result ->
                when (call.method) {
                    "getDeviceModel" -> result.success(deviceModel())
                    else -> result.notImplemented()
                }
            }
        }
    }

    /** The model for the session's device name: "Pixel 8", "samsung SM-S918B". */
    private fun deviceModel(): String {
        val model = Build.MODEL.orEmpty().trim()
        val maker = Build.MANUFACTURER.orEmpty().trim()
        // Google's own phones read best by model alone ("Pixel 8").
        if (maker.isEmpty() || maker.equals("Google", ignoreCase = true) ||
            model.startsWith(maker, ignoreCase = true)
        ) {
            return model
        }
        return "$maker $model".trim()
    }

    override fun onStart() {
        super.onStart()
        val filter = IntentFilter(Intent.ACTION_TIMEZONE_CHANGED)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(tzReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            registerReceiver(tzReceiver, filter)
        }
        tzRegistered = true
    }

    override fun onStop() {
        if (tzRegistered) {
            unregisterReceiver(tzReceiver)
            tzRegistered = false
        }
        super.onStop()
    }
}
