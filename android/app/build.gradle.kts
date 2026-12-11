import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// One version for both apps: read from the Windows app's Cargo.toml.
val hizou: String = rootDir.resolve("../src-tauri/Cargo.toml").readLines()
    .first { it.startsWith("version") }.substringAfter('"').substringBefore('"')
val (major, minor, patch) = hizou.split('.').map { it.toInt() }

// The release key lives outside the repo (never commit it): %USERPROFILE%\.hizou-release\
// android-release.jks, its password in android-release.pass beside it. HIZOU_ANDROID_KEYSTORE
// points elsewhere. Without it a release build comes out unsigned rather than debug-signed.
val releaseKey = File(System.getenv("HIZOU_ANDROID_KEYSTORE")
    ?: "${System.getProperty("user.home")}/.hizou-release/android-release.jks")
val releasePass = File(releaseKey.path.removeSuffix(".jks") + ".pass")

android {
    compileSdk = 37
    namespace = "app.hizou.library"
    defaultConfig {
        applicationId = "app.hizou.library"
        minSdk = 28
        targetSdk = 37
        versionCode = major * 10000 + minor * 100 + patch
        versionName = hizou
        ndk { abiFilters += listOf("arm64-v8a") }
    }
    if (releaseKey.isFile && releasePass.isFile) {
        signingConfigs.create("release") {
            storeFile = releaseKey
            storeType = "PKCS12"
            storePassword = releasePass.readText().trim()
            keyAlias = "hizou"
            keyPassword = storePassword
        }
    }
    buildTypes {
        // A test build sits beside the real one, with a library of its own.
        getByName("debug") { applicationIdSuffix = ".test" }
        getByName("release") {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }
    // wry's Logger.kt asks it whether this is a debug build
    buildFeatures { buildConfig = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging {
        // libraries are loaded straight from the APK, uncompressed (faster start, smaller install)
        jniLibs.useLegacyPackaging = false
    }
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

dependencies {
    implementation(project(":tauri"))
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
}
