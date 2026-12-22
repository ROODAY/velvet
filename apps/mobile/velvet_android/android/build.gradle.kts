group = "app.velvettasks.android"

plugins {
    id("com.android.library")
    id("kotlin-android")
}

android {
    namespace = "app.velvettasks.android"
    compileSdk = 36

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = JavaVersion.VERSION_17.toString()
    }

    defaultConfig {
        minSdk = 26
    }
}
