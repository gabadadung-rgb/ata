package id.ata.kasir

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiViewState

/**
 * Pada build RILIS, jalur daftar-lokal sementara tidak tersedia dan tidak pernah dikompilasi.
 */
object DaftarLokalKonfig {
    const val TERSEDIA: Boolean = false
    const val NAMA_DB: String = ""
    const val ALIAS_PEMBUNGKUS: String = ""
    const val NAMA_BERKAS_KUNCI: String = ""

    fun daftarAkun(
        mesin: FfiMesinKasir,
        namaToko: String,
        namaLengkap: String,
        email: String,
        pin: String,
    ): FfiViewState {
        throw IllegalStateException("Fitur tidak tersedia pada build rilis.")
    }

    @Composable
    fun TautanBelumPunyaAkun(
        onBukaDaftar: () -> Unit,
        modifier: Modifier = Modifier,
    ) {
        // Tidak ditampilkan pada build rilis.
    }

    @Composable
    fun LayarDaftarAkun(
        dataTerenkripsi: Boolean,
        modeLatihanAktif: Boolean,
        terhubung: Boolean,
        pesanError: String?,
        onKembaliMasuk: () -> Unit,
        onHapusError: () -> Unit,
        onKirimDaftar: (String, String, String, String) -> Unit,
    ) {
        // Tidak ditampilkan pada build rilis.
    }
}
