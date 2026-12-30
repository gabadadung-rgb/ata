plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "id.ata.kasir"
    // Compose BOM 2026.11.01 (ui-android 1.13.0) dan core-ktx 1.19.0 mewajibkan compileSdk >= 37.1.
    // minSdk (26) dan targetSdk (36) tetap dipertahankan sesuai ADR-0008.
    compileSdk {
        version = release(37) {
            minorApiLevel = 1
        }
    }

    defaultConfig {
        applicationId = "id.ata.kasir"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.camera.core)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    // Model bundled agar pemindaian barcode kamera tetap bekerja offline (ADR-0011).
    implementation(libs.mlkit.barcode.scanning)

    // Artefak @aar wajib dipakai di Android agar libjnidispatch.so ikut masuk ke APK.
    implementation("${libs.jna.get()}@aar")

    testImplementation(libs.junit)
    // Hanya untuk unit test JVM agar org.json.JSONObject bukan stub android.jar; tidak masuk APK.
    testImplementation(libs.org.json)

    // Khusus tes instrumentasi androidTest (tidak masuk APK rilis).
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.ext.junit)
}
