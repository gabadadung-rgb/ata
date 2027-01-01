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
        composeRule.onNodeWithTag("btn_buka_daftar").assertIsDisplayed().performClick()
        composeRule.onNodeWithTag("input_reg_store").performTextInput("Toko Uji Barang")
        composeRule.onNodeWithTag("input_reg_name").performTextInput("Pemilik Uji")
        composeRule.onNodeWithTag("input_reg_email").performTextInput("pemilik@uji.test")
        composeRule.onNodeWithTag("input_reg_pin").performTextInput(pinOwner)
        composeRule.onNodeWithTag("btn_daftar_dan_masuk").performScrollTo().performClick()
        composeRule.onNodeWithText("Rp 100.000").assertIsDisplayed().performClick()
        composeRule.onNodeWithTag("btn_buka_shift").performClick()
        composeRule.onNodeWithTag("kartu_shift_berhasil").assertIsDisplayed()
        composeRule.onNodeWithTag("btn_keluar").performClick()

        // Login sebagai Owner melalui keypad PIN LayarMasuk saat shift sudah terbuka.
        composeRule.onNodeWithTag("dropdown_akun").assertIsDisplayed().performClick()
        composeRule.onNodeWithText("Pemilik Uji").assertIsDisplayed().performClick()
        ketikPin(pinOwner)

        composeRule.onNodeWithTag("nav_tab_barang").assertIsDisplayed().performClick()
        composeRule.onNodeWithTag("layar_barang").assertIsDisplayed()

        // Tambah barang beserta harga beli write-only dan verifikasi tidak pernah tampil balik.
        composeRule.onNodeWithTag("btn_tambah_barang").performClick()
        composeRule.onNodeWithTag("sheet_tambah_barang").assertIsDisplayed()
        composeRule.onNodeWithTag("input_nama_barang").performTextInput("Gula Pasir Uji")
        composeRule.onNodeWithTag("input_harga_jual").performTextInput("18000")
        composeRule.onNodeWithTag("input_modal_barang_wo").performTextInput("14789")
        composeRule.onNodeWithTag("input_pin_simpan_barang").performScrollTo().performTextInput(pinOwner)
        simpanScreenshot("06_barang_tambah_potrait.png")

        composeRule.onNodeWithTag("btn_simpan_barang").performScrollTo().performClick()
        composeRule.onNodeWithText("Gula Pasir Uji").assertIsDisplayed()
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
        composeRule.onNodeWithTag("layar_barang").assertIsDisplayed()
        simpanScreenshot("07_barang_lanskap.png")

        // Kembalikan ke potrait.
        composeRule.activityRule.scenario.onActivity { activity ->
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
    }

    private fun ketikPin(pin: String) {
        pin.forEach { digit ->
            composeRule.onNodeWithTag("pin_key_$digit").performClick()
        }
        composeRule.waitForIdle()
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
