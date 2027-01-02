package id.ata.kasir

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.test.ext.junit.runners.AndroidJUnit4
import id.ata.kasir.ui.komponen.NavigasiBawahAta
import id.ata.kasir.ui.theme.AtaTheme
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.ata_ffi.FfiScreen

/**
 * Memastikan Kasir (`bolehKelolaBarang = false` dari Rust) tidak melihat tab Barang.
 */
@RunWith(AndroidJUnit4::class)
class NavigasiBawahKasirTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun kasir_tidak_melihat_tab_barang() {
        composeRule.setContent {
            AtaTheme {
                NavigasiBawahAta(
                    layarAktif = FfiScreen.JUAL,
                    bolehKelolaBarang = false,
                    onPilihLayar = {},
                )
            }
        }
        composeRule.onNodeWithTag("nav_tab_kasir").assertIsDisplayed()
        composeRule.onNodeWithTag("nav_tab_tutup").assertIsDisplayed()
        val tabBarang = composeRule.onAllNodes(
            androidx.compose.ui.test.hasTestTag("nav_tab_barang"),
        ).fetchSemanticsNodes()
        assertTrue("Kasir tidak boleh melihat tab Barang", tabBarang.isEmpty())
    }
}
