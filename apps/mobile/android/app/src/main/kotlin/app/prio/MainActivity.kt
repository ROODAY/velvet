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
        tzChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "app.prio/tz")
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
