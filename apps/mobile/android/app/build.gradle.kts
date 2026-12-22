import java.util.Properties

val keyPropsFile = rootProject.file("key.properties")
val keyProps = Properties().apply {
    if (keyPropsFile.exists()) keyPropsFile.inputStream().use { load(it) }
}

plugins {
    id("com.android.application")
    id("kotlin-android")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// The UnifiedPush connector brings com.google.crypto.tink:tink, another
// dependency tink-android: both ship the same classes. Keep one (the
// unifiedpush readme's fix).
configurations.all {
    val tink = "com.google.crypto.tink:tink-android:1.23.0"
    resolutionStrategy {
        force(tink)
        dependencySubstitution {
            substitute(module("com.google.crypto.tink:tink")).using(module(tink))
        }
    }
}

android {
    namespace = "app.velvettasks"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
        // flutter_local_notifications needs java.time on older Android.
        isCoreLibraryDesugaringEnabled = true
    }

    kotlinOptions {
        jvmTarget = JavaVersion.VERSION_17.toString()
    }

    defaultConfig {
        applicationId = "app.velvettasks"
        minSdk = 26
        targetSdk = flutter.targetSdkVersion
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        // The launcher label (AndroidManifest.xml's android:label).
        manifestPlaceholders["appLabel"] = "Velvet"
    }

    signingConfigs {
        // Only when android/key.properties exists (never in CI); otherwise release falls back to debug signing.
        if (keyPropsFile.exists()) {
            create("release") {
                fun req(name: String): String =
                    keyProps.getProperty(name)?.takeIf { it.isNotBlank() }
                        ?: throw GradleException("android/key.properties is missing '$name'")
                val store = rootProject.file(req("storeFile"))
                if (!store.exists()) {
                    throw GradleException("android/key.properties storeFile does not exist: $store " +
                            "(on Windows, write backslashes as \\\\ or use forward slashes)")
                }
                storeFile = store
                storePassword = req("storePassword")
                keyAlias = req("keyAlias")
                keyPassword = req("keyPassword")
            }
        } else {
            logger.warn("WARNING: release APK is debug-signed: android/key.properties not found")
        }
    }

    buildTypes {
        // Debug and profile builds get their own application id, so they
        // install beside the released app (app.velvettasks) with their own
        // data instead of replacing it. `namespace` stays: the Kotlin package
        // and the method channels don't change.
        debug {
            applicationIdSuffix = ".debug"
            manifestPlaceholders["appLabel"] = "Velvet debug"
        }
        getByName("profile") {
            applicationIdSuffix = ".profile"
            manifestPlaceholders["appLabel"] = "Velvet profile"
        }
        release {
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }
}

dependencies {
    // DartWork.kt; the version workmanager_android brings.
    implementation("androidx.work:work-runtime-ktx:2.11.2")
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs:2.1.4")
}

flutter {
    source = "../.."
}
