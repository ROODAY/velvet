package app.velvettasks

import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.PersistableBundle
import app.velvettasks.android.VelvetAndroidPlugin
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

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Not when Android recreates it: the tap was dealt with then.
        if (savedInstanceState == null) openFromWidget(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openFromWidget(intent)
    }

    private fun openFromWidget(intent: Intent) {
        // Opened from the recent apps, Android repeats the old intent.
        val old = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (intent.action != ACTION_WIDGET || old) return
        intent.dataString?.let { VelvetAndroidPlugin.open(it) }
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        PushEngines.appEngine = true
        tzChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "app.velvettasks/tz").also {
            it.setMethodCallHandler { call, result ->
                when (call.method) {
                    "getDeviceModel" -> result.success(deviceModel())
                    "copySensitive" -> {
                        val text = call.argument<String>("text")
                        if (text == null) {
                            result.error("bad_args", "no text", null)
                        } else {
                            copySensitive(text)
                            result.success(null)
                        }
                    }
                    else -> result.notImplemented()
                }
            }
        }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "app.velvettasks/platform")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "version" -> try {
                        result.success(versionInfo())
                    } catch (e: PackageManager.NameNotFoundException) {
                        result.error("unavailable", "no package info", null)
                    }
                    "appLabel" -> {
                        val pkg = call.argument<String>("package")
                        if (pkg == null) result.error("bad_args", "no package", null)
                        else result.success(appLabel(pkg))
                    }
                    else -> result.notImplemented()
                }
            }
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        // The app's Dart no longer listens to pushes; the next one needs a
        // background engine of its own (VelvetPushService).
        PushEngines.appEngine = false
        PushEngines.background = false
        super.cleanUpFlutterEngine(flutterEngine)
    }

    /**
     * The installed app's version name and build number. A split-per-abi
     * release build gets its ABI-prefixed code from Flutter's Gradle plugin:
     * abiVersionCode * 1000 + pubspec build number (so 2016 for 0.11.0+16
     * arm64). Show the pubspec number, hence `% 1000`.
     */
    private fun versionInfo(): Map<String, Any> {
        val info = packageManager.getPackageInfo(packageName, 0)
        val code = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            info.longVersionCode
        } else {
            @Suppress("DEPRECATION")
            info.versionCode.toLong()
        }
        return mapOf("name" to (info.versionName ?: ""), "code" to (code % 1000L).toInt())
    }

    /** The launcher label of [pkg], or null when it is not installed (or not visible). */
    private fun appLabel(pkg: String): String? = try {
        val info = packageManager.getApplicationInfo(pkg, 0)
        packageManager.getApplicationLabel(info).toString()
    } catch (e: PackageManager.NameNotFoundException) {
        null
    }

    /**
     * Puts a secret on the clipboard. On Android 13+ it is marked sensitive,
     * so the system's copy preview hides it; older versions get a plain clip.
     * Never logs the text.
     */
    private fun copySensitive(text: String) {
        val clip = ClipData.newPlainText("Velvet", text)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            clip.description.extras = PersistableBundle().apply {
                putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
            }
        }
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(clip)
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

    companion object {
        /** A tap on a widget; the data is its link. */
        const val ACTION_WIDGET = "app.velvettasks.WIDGET"
    }
}
