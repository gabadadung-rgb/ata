package id.ata.kasir

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.rules.TestRule
import org.junit.runner.RunWith

/**
 * Tes instrumentasi emulator Android untuk alur Daftar akun, Masuk, dan Buka Kasir
 * terhadap pustaka Rust nyata (`libata_ffi.so`, fitur `daftar-lokal`).
 */
@RunWith(AndroidJUnit4::class)
class LayarMasukDanBukaKasirTest {
    private val composeRule = createAndroidComposeRule<MainActivity>()

    @get:Rule
    val ruleChain: TestRule = RuleChain
        .outerRule(PembersihDataUji.rule())
        .around(composeRule)

    @Test
    fun alur_daftar_buka_kasir_masuk_pin_salah_dan_terkunci() {
        // Pastikan tidak ada pesan "Perangkat belum terdaftar".
        val adaBelumTerdaftar = composeRule.onAllNodes(
            androidx.compose.ui.test.hasText("Perangkat belum terdaftar", substring = true, ignoreCase = true),
        ).fetchSemanticsNodes()
        assertTrue("Pesan 'Perangkat belum terdaftar' tidak boleh muncul", adaBelumTerdaftar.isEmpty())

        // 1) Layar Masuk awal menampilkan tautan Daftar.
        composeRule.onNodeWithTag("btn_buka_daftar").assertIsDisplayed()
        simpanScreenshot("01_masuk_awal.png")

        // 2) Buka layar Daftar akun, isi data uji baru (bukan PIN contoh HTML), lalu Daftar & Masuk.
        composeRule.onNodeWithTag("btn_buka_daftar").performClick()
        composeRule.onNodeWithTag("btn_daftar_dan_masuk").assertIsDisplayed()
        simpanScreenshot("02_daftar_akun.png")

        composeRule.onNodeWithTag("input_reg_store").performTextInput("Warung Uji")
        composeRule.onNodeWithTag("input_reg_name").performTextInput("Rina Uji")
        composeRule.onNodeWithTag("input_reg_email").performTextInput("rina@uji.test")
        composeRule.onNodeWithTag("input_reg_pin").performTextInput("482913")
        composeRule.onNodeWithTag("btn_daftar_dan_masuk").performScrollTo().performClick()

        // 3) Langsung masuk ke layar Buka Kasir dengan sapaan nama lengkap.
        composeRule.onNodeWithTag("teks_sapaan_kasir").assertIsDisplayed()
        composeRule.onNodeWithText("Halo, Rina Uji").assertIsDisplayed()
        simpanScreenshot("03_buka_kasir.png")

        // Pilih chip Rp 100.000 lalu ketuk Buka Shift -> kartu hijau tampil di layar Buka Kasir.
        composeRule.onNodeWithText("Rp 100.000").assertIsDisplayed().performClick()
        composeRule.onNodeWithTag("btn_buka_shift").performClick()
        composeRule.onNodeWithTag("kartu_shift_berhasil").assertIsDisplayed()
        composeRule.onNodeWithText("Shift berhasil dibuka").assertIsDisplayed()
        composeRule.onNodeWithText("Modal awal laci tercatat Rp 100.000.").assertIsDisplayed()
        simpanScreenshot("04_shift_dibuka.png")

        // 4) Keluar ke layar Masuk -> akun baru muncul di dropdown (tanpa label peran).
        composeRule.onNodeWithTag("btn_keluar").performClick()
        composeRule.onNodeWithTag("dropdown_akun").assertIsDisplayed().performClick()
        composeRule.onNodeWithText("Rina Uji").assertIsDisplayed()
        val adaRole = composeRule.onAllNodes(
            androidx.compose.ui.test.hasText("owner", substring = true, ignoreCase = true),
        ).fetchSemanticsNodes()
        assertTrue("Dropdown akun tidak boleh menampilkan label peran", adaRole.isEmpty())
        simpanScreenshot("05_daftar_akun_terbuka.png")

        // 5) Pilih akun -> keypad PIN muncul.
        composeRule.onNodeWithText("Rina Uji").performClick()
        composeRule.waitForIdle()
        simpanScreenshot("06_keypad_pin.png")

        // 6) PIN salah -> sisa percobaan tampil.
        ketikPin("000000")
        composeRule.onNodeWithText("Sisa percobaan", substring = true).assertIsDisplayed()
        simpanScreenshot("07_pin_salah.png")

        // 7) 4x PIN salah lagi -> akun terkunci dengan X menit dari Rust.
        repeat(4) {
            ketikPin("000000")
        }
        composeRule.onNodeWithText("Terlalu banyak percobaan. Coba lagi dalam", substring = true)
            .assertIsDisplayed()
        composeRule.onNodeWithText("menit", substring = true).assertIsDisplayed()
        simpanScreenshot("08_terkunci.png")
    }

    private fun simpanScreenshot(namaBerkas: String) {
        composeRule.waitForIdle()
        Thread.sleep(250L)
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
