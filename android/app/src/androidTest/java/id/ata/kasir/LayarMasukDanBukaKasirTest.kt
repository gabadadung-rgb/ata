package id.ata.kasir

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Tes instrumentasi emulator Android untuk Layar Masuk & Buka Kasir
 * terhadap pustaka Rust nyata (`libata_ffi.so`, fitur `dev-seed`).
 */
@RunWith(AndroidJUnit4::class)
class LayarMasukDanBukaKasirTest {
    @get:Rule
    val composeRule = createAndroidComposeRule<MainActivity>()

    @Test
    fun alur_masuk_pin_salah_kunci_dan_buka_kasir() {
        // Aktifkan Mode Latihan (khusus debug, DB terpisah).
        composeRule.onNodeWithTag("btn_mode_latihan").assertIsDisplayed().performClick()
        composeRule.onNodeWithTag("banner_mode_latihan").assertIsDisplayed()
        simpanScreenshot("01_masuk_awal.png")

        // Pastikan tidak ada tautan/layar Daftar akun pada form Masuk.
        val adaBelumPunya = composeRule.onAllNodes(
            androidx.compose.ui.test.hasText("Belum punya akun", substring = true, ignoreCase = true),
        ).fetchSemanticsNodes()
        val adaTombolDaftar = composeRule.onAllNodes(
            androidx.compose.ui.test.hasText("Daftar", substring = false, ignoreCase = true),
        ).fetchSemanticsNodes()
        val adaDaftarAkun = composeRule.onAllNodes(
            androidx.compose.ui.test.hasText("Daftar akun", substring = true, ignoreCase = true),
        ).fetchSemanticsNodes()
        assertTrue(
            "Layar Masuk tidak boleh memuat tautan Daftar akun",
            adaBelumPunya.isEmpty() && adaTombolDaftar.isEmpty() && adaDaftarAkun.isEmpty(),
        )

        // Buka dropdown akun: wajib nama saja tanpa label peran.
        composeRule.onNodeWithTag("dropdown_akun").performClick()
        composeRule.onNodeWithText("Siti (Contoh)").assertIsDisplayed()
        composeRule.onNodeWithText("Budi (Contoh)").assertIsDisplayed()
        val adaRole = composeRule.onAllNodes(
            androidx.compose.ui.test.hasText("cashier", substring = true, ignoreCase = true),
        ).fetchSemanticsNodes()
        assertTrue("Dropdown akun tidak boleh menampilkan label peran", adaRole.isEmpty())
        simpanScreenshot("02_daftar_akun_terbuka.png")

        // Pilih Budi untuk uji keypad, PIN salah (sisa percobaan dari Rust), dan kunci 5x.
        composeRule.onNodeWithText("Budi (Contoh)").performClick()
        composeRule.waitForIdle()
        simpanScreenshot("03_keypad_pin.png")

        ketikPin("000000")
        composeRule.onNodeWithText("Sisa percobaan", substring = true).assertIsDisplayed()
        simpanScreenshot("04_pin_salah.png")

        repeat(4) {
            ketikPin("000000")
        }
        composeRule.onNodeWithText("terkunci", substring = true, ignoreCase = true).assertIsDisplayed()
        simpanScreenshot("05_terkunci.png")

        // Ganti ke Siti dan masuk dengan PIN 6 digit benar (kirim otomatis).
        composeRule.onNodeWithTag("btn_ganti_akun").performClick()
        composeRule.onNodeWithTag("dropdown_akun").performClick()
        composeRule.onNodeWithText("Siti (Contoh)").performClick()
        ketikPin("123456")

        // Layar Buka Kasir tampil dengan sapaan dan chip nominal berformat ribuan dari Rust.
        composeRule.onNodeWithTag("teks_sapaan_kasir").assertIsDisplayed()
        composeRule.onNodeWithText("Rp 100.000").assertIsDisplayed().performClick()
        composeRule.onNodeWithTag("pratinjau_modal_rupiah").assertIsDisplayed()
        simpanScreenshot("06_buka_kasir.png")

        composeRule.onNodeWithTag("btn_buka_shift").performClick()

        // Setelah Buka Shift berhasil, status shift terbuka tampil.
        composeRule.onNodeWithTag("layar_shift_terbuka").assertIsDisplayed()
        composeRule.onNodeWithTag("btn_keluar_shift_terbuka").performClick()
    }

    private fun simpanScreenshot(namaBerkas: String) {
        composeRule.waitForIdle()
        val instr = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation()
        val argDir = androidx.test.platform.app.InstrumentationRegistry.getArguments()
            .getString("additionalTestOutputDir")
            ?.takeIf { it.isNotBlank() }
            ?: throw AssertionError(
                "Argumen additionalTestOutputDir tidak tersedia; jalankan tes melalui Gradle connectedDebugAndroidTest.",
            )
        val dir = java.io.File(argDir)
        if (!dir.exists() && !dir.mkdirs()) {
            throw AssertionError("Gagal membuat folder additionalTestOutputDir: $argDir")
        }
        val bitmap = instr.uiAutomation.takeScreenshot()
            ?: throw AssertionError("Gagal mengambil screenshot emulator: $namaBerkas")
        val target = java.io.File(dir, namaBerkas)
        java.io.FileOutputStream(target).use { out ->
            val ok = bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
            if (!ok) {
                throw AssertionError("Gagal menyimpan PNG screenshot: $namaBerkas")
            }
        }
        bitmap.recycle()
    }

    private fun ketikPin(pin: String) {
        pin.forEach { ch ->
            composeRule.onNodeWithTag("pin_key_$ch").performClick()
        }
        composeRule.waitForIdle()
    }

    @Test
    fun kunci_rusak_atau_hilang_saat_db_ada_ditolak_tanpa_menimpa_db() {
        val ctx = androidx.test.platform.app.InstrumentationRegistry
            .getInstrumentation().targetContext
        val dirDb = java.io.File(ctx.noBackupFilesDir, "db_uji_failclosed")
        if (!dirDb.exists()) dirDb.mkdirs()
        val fileDb = java.io.File(dirDb, "uji_toko.db")
        val isiDbAsli = "isi-db-terenkripsi-uji-1234567890".toByteArray(Charsets.UTF_8)
        fileDb.writeBytes(isiDbAsli)
        val hashAwal = sha256Hex(fileDb.readBytes())

        val alias = "ata.uji.failclosed.v1"
        val namaKunciHilang = "uji_hilang.wrap"
        val fileKunciHilang = java.io.File(ctx.noBackupFilesDir, namaKunciHilang)
        if (fileKunciHilang.exists()) fileKunciHilang.delete()

        // 1) Kunci terbungkus hilang saat DB ada -> wajib Gagal, DB utuh, tidak ada berkas kunci baru.
        val hasilHilang = KunciDbKeystore.ambilAtauBuatKunci(
            context = ctx,
            aliasKeystore = alias,
            namaBerkasKunci = namaKunciHilang,
            fileDb = fileDb,
        )
        assertTrue("Harus gagal bila kunci hilang saat DB sudah ada", hasilHilang is KunciDbKeystore.HasilKunci.Gagal)
        assertTrue("Berkas DB wajib tetap ada", fileDb.exists())
        org.junit.Assert.assertEquals("Hash DB tidak boleh berubah", hashAwal, sha256Hex(fileDb.readBytes()))
        org.junit.Assert.assertFalse("Tidak boleh membuat berkas kunci baru", fileKunciHilang.exists())

        // 2) Kunci terbungkus rusak saat DB ada -> wajib Gagal, DB utuh, isi berkas kunci tidak ditimpa.
        val namaKunciRusak = "uji_rusak.wrap"
        val fileKunciRusak = java.io.File(ctx.noBackupFilesDir, namaKunciRusak)
        val isiRusak = byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16)
        fileKunciRusak.writeBytes(isiRusak)
        val hashKunciRusakAwal = sha256Hex(fileKunciRusak.readBytes())

        val hasilRusak = KunciDbKeystore.ambilAtauBuatKunci(
            context = ctx,
            aliasKeystore = alias,
            namaBerkasKunci = namaKunciRusak,
            fileDb = fileDb,
        )
        assertTrue("Harus gagal bila kunci rusak saat DB sudah ada", hasilRusak is KunciDbKeystore.HasilKunci.Gagal)
        org.junit.Assert.assertEquals("Hash DB tidak boleh berubah saat kunci rusak", hashAwal, sha256Hex(fileDb.readBytes()))
        org.junit.Assert.assertEquals("Berkas kunci rusak tidak boleh ditimpa kunci baru", hashKunciRusakAwal, sha256Hex(fileKunciRusak.readBytes()))

        // Bersihkan berkas sementara tes.
        fileKunciRusak.delete()
        fileDb.delete()
        dirDb.delete()
    }

    private fun sha256Hex(bytes: ByteArray): String {
        val digest = java.security.MessageDigest.getInstance("SHA-256").digest(bytes)
        return digest.joinToString("") { "%02x".format(it) }
    }
}
