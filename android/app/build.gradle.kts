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
    // JAR JNA desktop (versi 5.19.1, sama dengan AAR Android) agar unit test JVM dapat memuat libata_ffi.so host Linux; tidak masuk APK.
    testImplementation(libs.jna)
    // Hanya untuk unit test JVM agar org.json.JSONObject bukan stub android.jar; tidak masuk APK.
    testImplementation(libs.org.json)

    // Khusus tes instrumentasi androidTest (tidak masuk APK rilis).
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.ext.junit)
}

// Membangun pustaka host Linux `libata_ffi.so` ke folder `build/hostNative` (bukan `jniLibs`)
// agar unit test JVM dapat memanggil kode Rust asli tanpa memasukkan pustaka host ke APK.
val repoRootDir = rootProject.projectDir.parentFile
val hostNativeDir = layout.buildDirectory.dir("hostNative")

val buildHostAtaFfi by tasks.registering(Exec::class) {
    group = "verification"
    description = "Membangun libata_ffi.so versi host Linux untuk unit test JVM."
    workingDir = repoRootDir
    commandLine("cargo", "build", "--locked", "-p", "ata-ffi", "--lib", "--features", "dev-seed")
    outputs.upToDateWhen { false }
    outputs.dir(hostNativeDir)

    doLast {
        val osName = System.getProperty("os.name").lowercase()
        val namaPustaka = when {
            osName.contains("win") -> "ata_ffi.dll"
            osName.contains("mac") -> "libata_ffi.dylib"
            else -> "libata_ffi.so"
        }
        val sumber = File(repoRootDir, "target/debug/$namaPustaka")
        if (!sumber.isFile) {
            throw GradleException(
                "Pustaka host '$namaPustaka' tidak ditemukan di ${sumber.absolutePath}. testDebugUnitTest wajib gagal bila pustaka host tidak ada.",
            )
        }
        val tujuanDir = hostNativeDir.get().asFile
        tujuanDir.mkdirs()
        val tujuan = File(tujuanDir, namaPustaka)
        sumber.copyTo(tujuan, overwrite = true)
    }
}

tasks.withType<Test>().configureEach {
    dependsOn(buildHostAtaFfi)
    val dirHost = hostNativeDir.get().asFile
    systemProperty("jna.library.path", dirHost.absolutePath)
    systemProperty("java.library.path", dirHost.absolutePath)
    testLogging {
        events("passed", "skipped", "failed")
    }

    doFirst {
        val osName = System.getProperty("os.name").lowercase()
        val namaPustaka = when {
            osName.contains("win") -> "ata_ffi.dll"
            osName.contains("mac") -> "libata_ffi.dylib"
            else -> "libata_ffi.so"
        }
        val filePustaka = File(dirHost, namaPustaka)
        if (!filePustaka.isFile) {
            throw GradleException(
                "Pustaka host '$namaPustaka' tidak ditemukan di ${filePustaka.absolutePath}. testDebugUnitTest tidak boleh dilewati.",
            )
        }
    }
}

