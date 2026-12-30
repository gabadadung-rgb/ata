package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Tes PR-2.2: bila validasi Rust tidak tersedia, simpan dan tambah satuan wajib ditolak. */
class LayarTambahBarangValidasiTest {
    @Test
    fun validatorRustTidakTersediaMenolakTambahSatuanDanSimpan() {
        var berhasilDipanggil = false
        var pesanGagal: String? = null

        prosesValidasiSatuanTambahan(
            validator = null,
            nama = "Renceng",
            teksIsi = "10",
            teksHarga = "18000",
            bolehPecahan = false,
            onBerhasil = { berhasilDipanggil = true },
            onGagal = { pesanGagal = it },
        )
        assertFalse(berhasilDipanggil)
        assertEquals(PESAN_VALIDASI_RUST_TIDAK_TERSEDIA, pesanGagal)

        pesanGagal = null
        prosesValidasiFormBarang(
            validator = null,
            nama = "Kapal Api",
            kode = "KAPAL-01",
            rakUtama = "Rak A1",
            rakCadangan = "",
            titipan = false,
            pantauExp = true,
            teksPengingatHari = "",
            namaDasar = "Sachet",
            teksHargaDasar = "2000",
            bolehPecahanDasar = false,
            satuanTambahan = emptyList(),
            onBerhasil = { berhasilDipanggil = true },
            onGagal = { pesanGagal = it },
        )
        assertFalse(berhasilDipanggil)
        assertEquals(PESAN_VALIDASI_RUST_TIDAK_TERSEDIA, pesanGagal)
    }

    @Test
    fun kegagalanDariRustMeneruskanPesanDanTidakMenyimpan() {
        var berhasilDipanggil = false
        var pesanGagal: String? = null

        prosesValidasiFormBarang(
            validator = { _, _, _, _, _, _, _, _, _, _, _ ->
                Result.failure(IllegalArgumentException("Pengingat kedaluwarsa harus antara 0 sampai 3650 hari."))
            },
            nama = "Kapal Api",
            kode = "KAPAL-01",
            rakUtama = "",
            rakCadangan = "",
            titipan = false,
            pantauExp = true,
            teksPengingatHari = "999999999",
            namaDasar = "Sachet",
            teksHargaDasar = "2000",
            bolehPecahanDasar = false,
            satuanTambahan = emptyList(),
            onBerhasil = { berhasilDipanggil = true },
            onGagal = { pesanGagal = it },
        )
        assertFalse(berhasilDipanggil)
        assertTrue(pesanGagal.orEmpty().contains("3650"))
    }
}
