plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "id.ata.kasir"
    compileSdk = 35

    defaultConfig {
        applicationId = "id.ata.kasir"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildTypes {
        debug {
            val hashPendek = runCatching {
                ProcessBuilder("git", "rev-parse", "--short", "HEAD")
                    .directory(rootDir.parentFile)
                    .start()
                    .inputStream
                    .bufferedReader()
                    .readText()
                    .trim()
            }.getOrDefault("dev").ifEmpty { "dev" }
            val infoVersiDebug = "v${defaultConfig.versionName} ($hashPendek)"
            buildConfigField("boolean", "ALLOW_PRACTICE_MODE", "true")
            buildConfigField("String", "DEBUG_BUILD_INFO", "\"$infoVersiDebug\"")
        }
        release {
            isMinifyEnabled = false
            buildConfigField("boolean", "ALLOW_PRACTICE_MODE", "false")
            buildConfigField("String", "DEBUG_BUILD_INFO", "\"\"")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    sourceSets {
        getByName("main") {
            // Binding Kotlin hasil uniffi-bindgen ditaruh di build/ (tidak dilacak git)
            // agar tidak ikut dipindai oleh scripts/cek-thin-ui.sh.
            java.srcDir(layout.buildDirectory.dir("generated/source/uniffi/main/kotlin"))
        }
    }

    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.10.01")
    implementation(composeBom)
    androidTestImplementation(composeBom)

    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("net.java.dev.jna:jna:5.15.0@aar")
    implementation("com.google.mlkit:barcode-scanning:17.3.0")
    implementation("androidx.camera:camera-core:1.4.1")
    implementation("androidx.camera:camera-camera2:1.4.1")
    implementation("androidx.camera:camera-lifecycle:1.4.1")
    implementation("androidx.camera:camera-view:1.4.1")

    debugImplementation("androidx.compose.ui:ui-tooling")
    debugImplementation("androidx.compose.ui:ui-test-manifest")

    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
}
