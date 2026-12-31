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
                Result.failure(
                    uniffi.ata_ffi.FfiUiException.Kode(
                        code = uniffi.ata_ffi.FfiUiErrorCode.INVALID_INPUT,
                        detail = "Pengingat kedaluwarsa harus antara 0 sampai 3650 hari.",
                    ),
                )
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

    @Test
    fun errorFfiHanyaMenampilkanDetailTanpaCodeAtauDetailPrefix() {
        var berhasilDipanggil = false
        var pesanGagal: String? = null
        val errAsli = uniffi.ata_ffi.FfiUiException.Kode(
            code = uniffi.ata_ffi.FfiUiErrorCode.INVALID_INPUT,
            detail = "Kode barang tidak boleh kosong",
        )
        // Pastikan format bawaan UniFFI memang memuat prefix teknis.
        assertTrue(errAsli.message.orEmpty().contains("code="))
        assertTrue(errAsli.message.orEmpty().contains("detail="))

        prosesValidasiFormBarang(
            validator = { _, _, _, _, _, _, _, _, _, _, _ -> Result.failure(errAsli) },
            nama = "Kapal Api",
            kode = "",
            rakUtama = "",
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
        assertEquals("Kode barang tidak boleh kosong", pesanGagal)
        assertFalse(pesanGagal.orEmpty().contains("code="))
        assertFalse(pesanGagal.orEmpty().contains("detail="))
        assertFalse(pesanGagal.orEmpty().contains("sku"))

        pesanGagal = null
        prosesValidasiSatuanTambahan(
            validator = { _, _, _, _ ->
                Result.failure(
                    uniffi.ata_ffi.FfiUiException.Kode(
                        code = uniffi.ata_ffi.FfiUiErrorCode.INVALID_INPUT,
                        detail = "Nama satuan tidak boleh kosong",
                    ),
                )
            },
            nama = "",
            teksIsi = "10",
            teksHarga = "18000",
            bolehPecahan = false,
            onBerhasil = { berhasilDipanggil = true },
            onGagal = { pesanGagal = it },
        )
        assertFalse(berhasilDipanggil)
        assertEquals("Nama satuan tidak boleh kosong", pesanGagal)
    }

    @Test
    fun pesanValidasiUangHanyaMenampilkanDetailTanpaPrefixTeknis() {
        val errAsli = uniffi.ata_ffi.FfiUiException.Kode(
            code = uniffi.ata_ffi.FfiUiErrorCode.INVALID_INPUT,
            detail = "Masukkan uang diterima berupa angka bulat rupiah.",
        )
        assertTrue(errAsli.message.orEmpty().contains("code="))
        assertTrue(errAsli.message.orEmpty().contains("detail="))

        val tampil = ambilPesanDetailFfi(errAsli, "Uang diterima tidak valid.")
        assertEquals("Masukkan uang diterima berupa angka bulat rupiah.", tampil)
        assertFalse(tampil.contains("code="))
        assertFalse(tampil.contains("detail="))
    }
}
