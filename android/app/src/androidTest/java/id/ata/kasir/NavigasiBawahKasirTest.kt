package id.ata.kasir

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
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

    @Test
    fun owner_tab_barang_tampil_di_layar_kecil_3_tombol() {
        var dipilih: FfiScreen? = null
        composeRule.setContent {
            AtaTheme {
                androidx.compose.foundation.layout.Box(
                    modifier = androidx.compose.ui.Modifier
                        .size(width = 320.dp, height = 568.dp)
                        .padding(bottom = 48.dp),
                ) {
                    NavigasiBawahAta(
                        layarAktif = FfiScreen.JUAL,
                        bolehKelolaBarang = true,
                        onPilihLayar = { dipilih = it },
                        modifier = androidx.compose.ui.Modifier.align(
                            androidx.compose.ui.Alignment.BottomCenter,
                        ),
                    )
                }
            }
        }
        composeRule.onNodeWithTag("nav_tab_barang").assertIsDisplayed().performClick()
        assertTrue("Tab Barang harus dapat dipilih di layar kecil", dipilih == FfiScreen.BARANG)
    }
}
