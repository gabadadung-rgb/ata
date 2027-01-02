package id.ata.kasir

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
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.rules.TestRule
import org.junit.runner.RunWith

/**
 * Tes emulator dari layar utama untuk seluruh sambungan UI fitur Inventory `1d`, `2`, `3`, `4`, `5`
 * beserta screenshot untuk pemilik proyek.
 */
@RunWith(AndroidJUnit4::class)
class FiturInventoryTerpaduTest {
    private val composeRule = createAndroidComposeRule<MainActivity>()

    @get:Rule
    val ruleChain: TestRule = RuleChain
        .outerRule(PembersihDataUji.rule())
        .around(composeRule)

    @Test
    fun semua_fitur_inventory_dibuka_dari_layar_utama() {
        val pinOwner = "482913"

        // 1. Dari Layar Masuk (HP masih kosong): cek tombol Lupa PIN & Pulihkan Cadangan.
        wajibTampilTag("btn_lupa_pin_masuk").performClick()
        wajibTampilTag("dialog_pemulihan_masuk")
        wajibTampilTag("tab_pulihkan_cadangan").performClick()
        simpanScreenshot("08_pemulihan_masuk.png")
        composeRule.onNodeWithTag("btn_tutup_pemulihan_masuk").performClick()

        // Daftar akun Owner -> Buka Shift -> tab Barang.
        wajibTampilTag("btn_buka_daftar").performClick()
        composeRule.onNodeWithTag("input_reg_store").performTextInput("Toko Uji Lengkap")
        composeRule.onNodeWithTag("input_reg_name").performTextInput("Pemilik Lengkap")
        composeRule.onNodeWithTag("input_reg_email").performTextInput("lengkap@uji.test")
        composeRule.onNodeWithTag("input_reg_pin").performTextInput(pinOwner)
        composeRule.onNodeWithTag("btn_daftar_dan_masuk").performScrollTo().performClick()
        wajibTampilTeks("Rp 100.000").performClick()
        composeRule.onNodeWithTag("btn_buka_shift").performScrollTo().performClick()
        wajibTampilTag("kartu_shift_berhasil")
        wajibTampilTag("nav_tab_barang").performClick()
        wajibTampilTag("layar_barang")

        // Tambah satu barang contoh + cek 3 tab v10 (Manual, Paket Sembako, Impor CSV) + Expired Awal.
        composeRule.onNodeWithTag("btn_tambah_barang").performClick()
        wajibTampilTag("sheet_tambah_barang")
        wajibTampilTag("tab_tambah_paket").performClick()
        wajibTampilTag("panel_paket_sembako")
        simpanScreenshot("14_tambah_paket_sembako.png")
        wajibTampilTag("tab_tambah_csv").performClick()
        wajibTampilTag("panel_impor_csv_v10")
        wajibTampilTag("btn_unduh_template_csv").assertIsDisplayed()
        simpanScreenshot("15_tambah_impor_csv.png")
        wajibTampilTag("tab_tambah_manual").performClick()
        wajibTampilTag("btn_kamera_barcode_form").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag("input_nama_barang").performScrollTo().performTextInput("Rokok Uji")
        composeRule.onNodeWithTag("input_harga_jual").performScrollTo().performTextInput("25000")
        composeRule.onNodeWithTag("input_pin_simpan_barang").performScrollTo().performTextInput(pinOwner)
        composeRule.onNodeWithTag("btn_exp_6_bln").performScrollTo().performClick()
        composeRule.onNodeWithTag("btn_simpan_barang").assertIsDisplayed().performClick()
        wajibTampilTeks("Rokok Uji")

        // Cek bar filter Aktif / Tipis / Exp / Arsip.
        wajibTampilTag("baris_filter_barang_v10")
        wajibTampilTag("filter_tipis").performClick()
        wajibTampilTag("filter_exp").performClick()
        wajibTampilTag("filter_arsip").performClick()
        wajibTampilTag("filter_aktif").performClick()

        // 2. Fitur 1d: Stok (stok awal, batas minimum, tampilan bertingkat, peringatan).
        wajibTampilTeks("Kelola Stok").performClick()
        wajibTampilTag("sheet_stok_barang")
        composeRule.onNodeWithTag("input_jumlah_stok").performScrollTo().performTextInput("35")
        composeRule.onNodeWithTag("btn_simpan_stok_awal").performScrollTo().performClick()
        wajibTampilTag("teks_stok_bertingkat")
        composeRule.onNodeWithTag("input_stok_minimum").performScrollTo().performTextInput("50")
        composeRule.onNodeWithTag("btn_atur_stok_minimum").performScrollTo().performClick()
        wajibTampilTag("peringatan_stok_barang")
        simpanScreenshot("09_barang_stok.png")
        composeRule.onNodeWithTag("btn_tutup_sheet_stok").performScrollTo().performClick()

        // 3. Fitur 2: Scan Barcode (kamera ML Kit offline / scanner HID).
        wajibTampilTag("btn_scan_barcode_cari").performClick()
        wajibTampilTag("dialog_scan_barcode")
        composeRule.onNodeWithTag("input_barcode_scan_mentah").performTextInput("8999999999999")
        composeRule.onNodeWithTag("btn_kirim_barcode_scan").performClick()
        wajibTampilTag("status_scan_barcode")
        simpanScreenshot("10_barang_scan_barcode.png")
        composeRule.onNodeWithTag("btn_tutup_scan_barcode").performClick()

        // 4. Fitur 3: Menu Keamanan -> Cadangan & Kode Pemulihan (SAF).
        wajibTampilTag("btn_menu_keamanan").performClick()
        wajibTampilTag("dialog_cadangan_keamanan")
        wajibTampilTag("btn_csv_cadangan").performClick()
        wajibTampilTag("sheet_csv_dan_cadangan")
        composeRule.onNodeWithTag("btn_ekspor_csv").performScrollTo().performClick()
        wajibTampilTag("hasil_ekspor_csv")
        wajibTampilTag("btn_simpan_file_csv").performScrollTo().assertIsDisplayed()
        wajibTampilTag("btn_impor_csv").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag("input_pin_csv_cadangan").performScrollTo().performTextInput(pinOwner)
        composeRule.onNodeWithTag("btn_terbitkan_kode_pemulihan").performScrollTo().performClick()
        wajibTampilTeks("Saya Sudah Mencatat").performClick()
        wajibTampilTag("btn_buat_cadangan").performScrollTo().assertIsDisplayed()
        wajibTampilTag("btn_pulihkan_cadangan_barang").performScrollTo().assertIsDisplayed()
        simpanScreenshot("11_barang_csv_cadangan.png")
        composeRule.onNodeWithTag("btn_tutup_csv_cadangan").performScrollTo().performClick()

        // 5. Fitur 4: Menu Keamanan -> Karyawan (tambah, aktifkan izin, antrean menunggu diperiksa).
        wajibTampilTag("btn_menu_keamanan").performClick()
        wajibTampilTag("btn_karyawan").performClick()
        wajibTampilTag("sheet_karyawan_dan_izin")
        composeRule.onNodeWithTag("input_pin_owner_karyawan").performScrollTo().performTextInput(pinOwner)
        composeRule.onNodeWithTag("input_nama_karyawan").performScrollTo().performTextInput("Budi")
        composeRule.onNodeWithTag("input_pin_karyawan").performScrollTo().performTextInput("112233")
        composeRule.onNodeWithTag("btn_simpan_karyawan").performScrollTo().performClick()
        wajibTampilTag("btn_izin_tambah_Budi").performScrollTo().performClick()
        wajibTampilTag("judul_menunggu_diperiksa").performScrollTo().assertIsDisplayed()
        simpanScreenshot("12_barang_karyawan.png")
        composeRule.onNodeWithTag("btn_tutup_karyawan").performScrollTo().performClick()

        // 6. Fitur 5: Menu Keamanan -> Margin Owner (nyalakan kunci, buka margin per barang).
        wajibTampilTag("btn_menu_keamanan").performClick()
        wajibTampilTag("btn_margin_owner").performClick()
        wajibTampilTag("sheet_margin_owner")
        composeRule.onNodeWithTag("input_pin_margin_owner").performScrollTo().performTextInput(pinOwner)
        composeRule.onNodeWithTag("btn_nyalakan_margin").performScrollTo().performClick()
        wajibTampilTag("status_kunci_margin_aktif")
        wajibTampilTeks("Buka Margin").performScrollTo().performClick()
        wajibTampilTeks("belum bisa dibaca")
        simpanScreenshot("13_barang_margin_owner.png")
        composeRule.onNodeWithTag("btn_tutup_margin_owner").performScrollTo().performClick()
    }

    private fun wajibTampilTag(tag: String) = run {
        try {
            composeRule.waitUntil(10_000L) {
                composeRule.onAllNodes(androidx.compose.ui.test.hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()
            }
        } catch (e: androidx.compose.ui.test.ComposeTimeoutException) {
            throw AssertionError("Timeout menunggu testTag='$tag' (${e.message})", e)
        }
        composeRule.onNodeWithTag(tag)
    }

    private fun wajibTampilTeks(teks: String) = run {
        try {
            composeRule.waitUntil(10_000L) {
                composeRule.onAllNodes(
                    androidx.compose.ui.test.hasText(teks, substring = true),
                ).fetchSemanticsNodes().isNotEmpty()
            }
        } catch (e: androidx.compose.ui.test.ComposeTimeoutException) {
            throw AssertionError("Timeout menunggu teks='$teks' (${e.message})", e)
        }
        composeRule.onNodeWithText(teks, substring = true)
    }

    private fun simpanScreenshot(namaFile: String) {
        composeRule.waitForIdle()
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val bitmap = instrumentation.uiAutomation.takeScreenshot() ?: return
        val argDir = InstrumentationRegistry.getArguments().getString("additionalTestOutputDir")
            ?: throw AssertionError(
                "Argumen additionalTestOutputDir tidak tersedia; jalankan tes melalui Gradle connectedDebugAndroidTest.",
            )
        val dir = File(argDir)
        if (!dir.exists() && !dir.mkdirs()) {
            throw AssertionError("Gagal membuat folder additionalTestOutputDir: $argDir")
        }
        File(dir, namaFile).outputStream().use { out ->
            bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
        }
    }
}
