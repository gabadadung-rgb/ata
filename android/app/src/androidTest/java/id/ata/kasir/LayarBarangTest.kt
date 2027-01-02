package id.ata.kasir

import android.content.pm.ActivityInfo
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.rules.TestRule
import org.junit.runner.RunWith

/**
 * Tes instrumentasi emulator Android untuk layar Barang (`PR Barang`)
 * termasuk simpan barang dengan `harga_beli` write-only dan screenshot potrait + lanskap.
 */
@RunWith(AndroidJUnit4::class)
class LayarBarangTest {
    private val composeRule = createAndroidComposeRule<MainActivity>()

    @get:Rule
    val ruleChain: TestRule = RuleChain
        .outerRule(PembersihDataUji.rule())
        .around(composeRule)

    @Test
    fun owner_kelola_barang_potrait_dan_lanskap() {
        val pinOwner = "482913"

        // Mulai selalu dari DB bersih: daftar akun Owner lokal (khusus debug).
        wajibTampilTag("btn_buka_daftar").performClick()
        composeRule.onNodeWithTag("input_reg_store").performTextInput("Toko Uji Barang")
        composeRule.onNodeWithTag("input_reg_name").performTextInput("Pemilik Uji")
        composeRule.onNodeWithTag("input_reg_email").performTextInput("pemilik@uji.test")
        composeRule.onNodeWithTag("input_reg_pin").performTextInput(pinOwner)
        composeRule.onNodeWithTag("btn_daftar_dan_masuk").performScrollTo().performClick()
        wajibTampilTeks("Rp 100.000").performClick()
        composeRule.onNodeWithTag("btn_buka_shift").performScrollTo().performClick()
        composeRule.waitForIdle()
        try {
            composeRule.onNodeWithTag("kartu_shift_berhasil").performScrollTo().assertIsDisplayed()
        } catch (e: AssertionError) {
            val errNodes = composeRule.onAllNodes(
                androidx.compose.ui.test.hasTestTag("pesan_error_modal"),
            ).fetchSemanticsNodes()
            val detail = errNodes.joinToString { it.config.toString() }
            throw AssertionError("Node testTag='kartu_shift_berhasil' tidak tampil (pesan_error_modal=$detail): ${e.message}", e)
        }

        // Navigasi langsung dari layar Buka Kasir (pasca buka shift) ke tab Barang tanpa keluar/masuk ulang.
        wajibTampilTag("nav_tab_barang").performClick()
        wajibTampilTag("layar_barang")

        // Tambah barang beserta harga beli write-only dan verifikasi tidak pernah tampil balik.
        composeRule.onNodeWithTag("btn_tambah_barang").performClick()
        wajibTampilTag("sheet_tambah_barang")
        composeRule.onNodeWithTag("input_nama_barang").performScrollTo().performTextInput("Gula Pasir Uji")
        composeRule.onNodeWithTag("input_harga_jual").performScrollTo().performTextInput("18000")
        composeRule.onNodeWithTag("input_modal_barang_wo").performScrollTo().performTextInput("14789")
        composeRule.onNodeWithTag("input_pin_simpan_barang").performScrollTo().performTextInput(pinOwner)
        simpanScreenshot("06_barang_tambah_potrait.png")

        composeRule.onNodeWithTag("btn_simpan_barang").assertIsDisplayed().performClick()
        wajibTampilTeks("Gula Pasir Uji")
        val bocor = composeRule.onAllNodes(
            androidx.compose.ui.test.hasText("14.789", substring = true),
        ).fetchSemanticsNodes()
        assertTrue("Nominal harga beli polos tidak boleh muncul di layar", bocor.isEmpty())
        simpanScreenshot("05_barang_potrait.png")

        // Putar ke lanskap dan ambil screenshot.
        composeRule.activityRule.scenario.onActivity { activity ->
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
        }
        composeRule.waitForIdle()
        Thread.sleep(600L)
        wajibTampilTag("layar_barang")
        simpanScreenshot("07_barang_lanskap.png")

        // Kembalikan ke potrait.
        composeRule.activityRule.scenario.onActivity { activity ->
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
        composeRule.waitForIdle()

        // Pastikan pencarian barang lewat Rust bekerja.
        composeRule.onNodeWithTag("input_cari_barang").performTextInput("Gula")
        wajibTampilTeks("Gula Pasir Uji")

        // Tutup & buka ulang activity saat shift masih terbuka -> login ulang -> tab Barang tetap terbuka.
        composeRule.activityRule.scenario.recreate()
        composeRule.waitForIdle()
        wajibTampilTag("teks_versi_debug")
        wajibTampilTag("dropdown_akun").performClick()
        wajibTampilTeks("Pemilik Uji").performClick()
        pinOwner.forEach { d ->
            composeRule.onNodeWithTag("pin_key_$d").performClick()
        }
        wajibTampilTag("layar_shift_terbuka")
        wajibTampilTag("nav_tab_barang").performClick()
        wajibTampilTag("layar_barang")
        wajibTampilTeks("Gula Pasir Uji")
    }

    @Test
    fun owner_simpan_dan_tambah_lagi_tanpa_pin_ulang() {
        val pinOwner = "593714"
        wajibTampilTag("btn_buka_daftar").performClick()
        composeRule.onNodeWithTag("input_reg_store").performTextInput("Toko Uji Cepat")
        composeRule.onNodeWithTag("input_reg_name").performTextInput("Pemilik Cepat")
        composeRule.onNodeWithTag("input_reg_email").performTextInput("cepat@uji.test")
        composeRule.onNodeWithTag("input_reg_pin").performTextInput(pinOwner)
        composeRule.onNodeWithTag("btn_daftar_dan_masuk").performScrollTo().performClick()
        composeRule.waitUntil(timeoutMillis = 10_000L) {
            composeRule.onAllNodes(androidx.compose.ui.test.hasText("Rp 100.000"))
                .fetchSemanticsNodes().isNotEmpty()
        }
        wajibTampilTeks("Rp 100.000").performClick()
        composeRule.onNodeWithTag("btn_buka_shift").performScrollTo().performClick()
        composeRule.waitUntil(timeoutMillis = 10_000L) {
            composeRule.onAllNodes(androidx.compose.ui.test.hasTestTag("kartu_shift_berhasil"))
                .fetchSemanticsNodes().isNotEmpty()
        }
        composeRule.onNodeWithTag("kartu_shift_berhasil").performScrollTo().assertIsDisplayed()

        wajibTampilTag("nav_tab_barang").performClick()
        wajibTampilTag("layar_barang")

        // Barang 1: pakai PIN + tombol Simpan & Tambah Lagi.
        composeRule.onNodeWithTag("btn_tambah_barang").performClick()
        wajibTampilTag("sheet_tambah_barang")
        composeRule.onNodeWithTag("input_nama_barang").performScrollTo().performTextInput("Rokok Uji")
        composeRule.onNodeWithTag("input_harga_jual").performScrollTo().performTextInput("25000")
        composeRule.onNodeWithTag("petunjuk_sesi_pin", useUnmergedTree = true)
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onNodeWithTag("input_pin_simpan_barang").performScrollTo().performTextInput(pinOwner)
        Thread.sleep(500L)
        composeRule.waitForIdle()

        // Bukti Opsi B: footer tetap dan kedua tombol wajib terlihat saat keyboard terbuka!
        composeRule.onNodeWithTag("footer_sheet_tambah_barang", useUnmergedTree = true).assertExists()
        try {
            composeRule.waitUntil(timeoutMillis = 3_000L) {
                runCatching {
                    composeRule.onNodeWithTag("btn_simpan_dan_tambah_lagi").assertIsDisplayed()
                    composeRule.onNodeWithTag("btn_simpan_barang").assertIsDisplayed()
                    true
                }.getOrDefault(false)
            }
        } catch (e: androidx.compose.ui.test.ComposeTimeoutException) {
            simpanScreenshot("99_gagal_footer_keyboard.png")
            throw AssertionError("Tombol footer tetap tidak tampil saat keyboard terbuka", e)
        }
        wajibTampilTag("btn_simpan_dan_tambah_lagi")
        wajibTampilTag("btn_simpan_barang")
        simpanScreenshot("08_barang_footer_keyboard.png")

        composeRule.onNodeWithTag("btn_simpan_dan_tambah_lagi").performClick()
        composeRule.waitForIdle()

        // Sheet tetap terbuka, sesi aktif (tanpa kolom PIN), dan pesan sukses tampil di footer tetap.
        wajibTampilTag("sheet_tambah_barang")
        try {
            composeRule.waitUntil(timeoutMillis = 5_000L) {
                composeRule.onAllNodes(
                    androidx.compose.ui.test.hasTestTag("pesan_sukses_sheet_barang"),
                    useUnmergedTree = true,
                ).fetchSemanticsNodes().isNotEmpty()
            }
        } catch (e: androidx.compose.ui.test.ComposeTimeoutException) {
            simpanScreenshot("99_gagal_simpan_tambah_lagi.png")
            val errNodes = composeRule.onAllNodes(
                androidx.compose.ui.test.hasTestTag("pesan_error_barang"),
                useUnmergedTree = true,
            ).fetchSemanticsNodes()
            val detail = errNodes.joinToString { it.config.toString() }
            throw AssertionError(
                "Node testTag='pesan_sukses_sheet_barang' tidak tampil setelah Simpan & Tambah Lagi (pesan_error_barang=$detail)",
                e,
            )
        }
        composeRule.onNodeWithTag("pesan_sukses_sheet_barang", useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithTag("status_sesi_barang_aktif", useUnmergedTree = true)
            .performScrollTo()
            .assertIsDisplayed()

        // Barang 2: tanpa ketik PIN ulang!
        composeRule.onNodeWithTag("input_nama_barang").performScrollTo().performTextInput("Mi Uji")
        composeRule.onNodeWithTag("input_harga_jual").performScrollTo().performTextInput("3500")
        composeRule.onNodeWithTag("btn_simpan_barang").assertIsDisplayed().performClick()
        composeRule.waitForIdle()

        wajibTampilTeks("Rokok Uji")
        wajibTampilTeks("Mi Uji")
    }

    private fun wajibTampilTag(tag: String) =
        try {
            composeRule.onNodeWithTag(tag).assertIsDisplayed()
        } catch (e: AssertionError) {
            throw AssertionError("Node testTag='$tag' tidak tampil: ${e.message}", e)
        }

    private fun wajibTampilTeks(teks: String) =
        try {
            composeRule.onNodeWithText(teks).assertIsDisplayed()
        } catch (e: AssertionError) {
            throw AssertionError("Node text='$teks' tidak tampil: ${e.message}", e)
        }

    private fun simpanScreenshot(namaBerkas: String) {
        composeRule.waitForIdle()
        Thread.sleep(250L)
        val instr = InstrumentationRegistry.getInstrumentation()
        val argDir = InstrumentationRegistry.getArguments()
            .getString("additionalTestOutputDir")
            ?.takeIf { it.isNotBlank() }
            ?: throw AssertionError(
                "Argumen additionalTestOutputDir tidak tersedia; jalankan tes melalui Gradle connectedDebugAndroidTest.",
            )
        val dir = File(argDir)
        if (!dir.exists() && !dir.mkdirs()) {
            throw AssertionError("Gagal membuat folder additionalTestOutputDir: $argDir")
        }
        val bitmap = instr.uiAutomation.takeScreenshot()
            ?: throw AssertionError("Gagal mengambil screenshot: $namaBerkas")
        val target = File(dir, namaBerkas)
        target.outputStream().use { out ->
            bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
        }
    }
}
