package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Tes unit PR-4e: isolasi Mode Latihan, penjaga ketuk ganda, dan pesan gagal bahasa awam. */
class PengaturBarangSatuanTest {
    @Test
    fun modeLatihanTidakPernahMemasangKlienServer() {
        val dipanggil = mutableListOf<Pair<Boolean, Boolean>>()
        val aturanPalsu: (Boolean, Boolean) -> Boolean = { latihan, terdaftar ->
            dipanggil.add(latihan to terdaftar)
            !latihan && terdaftar
        }
        assertFalse(PengaturBarangSatuan.bolehPasangKlienSinkron(true, false, aturanPalsu))
        assertFalse(PengaturBarangSatuan.bolehPasangKlienSinkron(true, true, aturanPalsu))
        assertFalse(PengaturBarangSatuan.bolehPasangKlienSinkron(false, false, aturanPalsu))
        assertTrue(PengaturBarangSatuan.bolehPasangKlienSinkron(false, true, aturanPalsu))
        assertEquals(
            listOf(true to false, true to true, false to false, false to true),
            dipanggil,
        )
    }

    @Test
    fun penjagaSimpanGandaMenolakKetukanKedua() {
        val penjaga = PenjagaSimpanGanda()
        assertTrue(penjaga.mulai())
        assertTrue(penjaga.sedangSimpan())
        assertFalse(penjaga.mulai())
        penjaga.selesai()
        assertFalse(penjaga.sedangSimpan())
        assertTrue(penjaga.mulai())
    }

    @Test
    fun pesanErrorSatuanMemberiArahanJelas() {
        val nonaktif = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.UNIT_INACTIVE,
        )
        assertTrue(nonaktif.contains("Hapus baris ini"))

        val isiBerubah = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.UNIT_CONVERSION_CHANGED,
        )
        assertTrue(isiBerubah.contains("tambahkan ulang"))

        val tidakCocok = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.UNIT_PRODUCT_MISMATCH,
        )
        assertTrue(tidakCocok.contains("tidak cocok"))

        val tolakNominal = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.UNIT_NOMINAL_NOT_ALLOWED,
        )
        assertTrue(tolakNominal.contains("Utuh"))

        val tolakPecahan = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.UNIT_FRACTION_NOT_ALLOWED,
        )
        assertTrue(tolakPecahan.contains("bulat"))

        val rahasia = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.FORBIDDEN_COST_FIELD,
        )
        assertTrue(rahasia.contains("harga setor"))

        val bukanPositif = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.NON_POSITIVE_AMOUNT,
        )
        assertTrue(bukanPositif.contains("lebih dari 0"))

        val detailAsli = "SKU 'SKU-1' sudah dipakai barang lain. Gunakan SKU lain."
        assertEquals(
            detailAsli,
            PengaturBarangSatuan.terjemahkanErrorSatuan(
                uniffi.ata_ffi.FfiUiErrorCode.INVALID_INPUT,
                detailAsli,
            ),
        )
        assertTrue(
            PengaturBarangSatuan.terjemahkanErrorSatuan(
                uniffi.ata_ffi.FfiUiErrorCode.INVALID_INPUT,
                "   ",
            ).contains("Masukan tidak valid"),
        )

        val dbErr = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.DB_ERROR,
            "SELECT * FROM rahasia",
        )
        assertTrue(dbErr.contains("Penyimpanan lokal bermasalah"))
        assertFalse(dbErr.contains("SELECT"))

        // Keputusan hanya dari code, bukan teks detail yang menyesatkan.
        val menyesatkan = PengaturBarangSatuan.terjemahkanErrorSatuan(
            uniffi.ata_ffi.FfiUiErrorCode.UNIT_INACTIVE,
            "payload memuat harga_setor dan tidak boleh dijual pecahan",
        )
        assertTrue(menyesatkan.contains("sudah tidak aktif"))

        assertEquals(16, PengaturBarangSatuan.uuidKe16Byte { ByteArray(16) }.size)
    }

    @Test
    fun modeUjiDitolakDiBuildRilis() {
        val semuaModeUji = listOf(
            "daftar_barang",
            "tambah_barang",
            "jual_satuan",
            "pesan_gagal",
            "uji_persistensi_simpan",
            "uji_keranjang_hapus",
            "layar_awal",
            "uji_tombol_cepat",
            "tidak_dikenal",
        )
        for (mode in semuaModeUji) {
            assertEquals(null, PengaturBarangSatuan.layarUjiDiizinkan(adalahDebug = false, namaLayarIntent = mode))
        }
        assertEquals(
            "uji_persistensi_simpan",
            PengaturBarangSatuan.layarUjiDiizinkan(adalahDebug = true, namaLayarIntent = "uji_persistensi_simpan"),
        )
        assertEquals(
            "uji_keranjang_hapus",
            PengaturBarangSatuan.layarUjiDiizinkan(adalahDebug = true, namaLayarIntent = "uji_keranjang_hapus"),
        )
        assertEquals(
            null,
            PengaturBarangSatuan.layarUjiDiizinkan(adalahDebug = true, namaLayarIntent = "tidak_dikenal"),
        )
    }

    @Test
    fun penjagaVersiPratinjauMenolakHasilLama() {
        val penjaga = PenjagaVersiPratinjau()
        val kunciAwal = "0|NOMINAL|5000"
        val kunciBaru = "0|NOMINAL|10000"

        val versi1 = penjaga.mulai(kunciAwal)
        assertTrue(penjaga.apakahHasilMasihBerlaku(versi1, kunciAwal))

        val versi2 = penjaga.mulai(kunciBaru)
        assertFalse(penjaga.apakahHasilMasihBerlaku(versi1, kunciAwal))
        assertFalse(penjaga.apakahHasilMasihBerlaku(versi1, kunciBaru))
        assertFalse(penjaga.apakahHasilMasihBerlaku(versi2, kunciAwal))
        assertTrue(penjaga.apakahHasilMasihBerlaku(versi2, kunciBaru))
    }
}
