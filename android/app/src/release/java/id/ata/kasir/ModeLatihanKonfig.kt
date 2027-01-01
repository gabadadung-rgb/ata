package id.ata.kasir

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import uniffi.ata_ffi.FfiMesinKasir

/**
 * Pada build RILIS, Mode Latihan tidak tersedia dan data contoh tidak pernah diisi.
 */
object ModeLatihanKonfig {
    const val TERSEDIA: Boolean = false

    fun isiDataContohBilaPerlu(mesin: FfiMesinKasir, modeLatihan: Boolean) {
        // Tidak ada aksi pada build rilis.
    }

    @Composable
    fun Tombol(
        aktif: Boolean,
        onToggle: () -> Unit,
        modifier: Modifier = Modifier,
    ) {
        // Tidak ditampilkan pada build rilis.
    }

    @Composable
    fun Banner(
        onKeluar: () -> Unit,
        modifier: Modifier = Modifier,
    ) {
        // Tidak ditampilkan pada build rilis.
    }
}
