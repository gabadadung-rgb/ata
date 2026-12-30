package id.ata.kasir

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.ata_ffi.ujiRuntimeKriptoDanSqlcipher
import uniffi.ata_ffi.versiCore

/**
 * Tes instrumentasi Android (Pilihan B): memuat `libata_ffi.so` langsung di dalam
 * proses aplikasi Android dan menjalankan uji `SQLCipher` + `aws-lc-rs` + `Ed25519`
 * (`verify_strict`) lewat fungsi khusus feature Cargo `uji-runtime`.
 */
@RunWith(AndroidJUnit4::class)
class UjiRuntimeFfiTest {
    @Test
    fun libataFfiBerjalanDiProsesAplikasiAndroid() {
        System.loadLibrary("ata_ffi")
        val versi = versiCore()
        assertTrue("versi_core() tidak boleh kosong", versi.isNotBlank())

        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val dbFile = File(ctx.cacheDir, "uji_runtime_ffi_4p2.db")
        val hasil = ujiRuntimeKriptoDanSqlcipher(dbFile.absolutePath)
        assertEquals("OK:sqlcipher+aws-lc-rs+ed25519", hasil)
    }
}
