package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Tes unit PR-4e: isolasi Mode Latihan, penjaga ketuk ganda, dan pesan gagal bahasa awam. */
class PengaturBarangSatuanTest {
    @Test
    fun modeLatihanTidakPernahMemasangKlienServer() {
        assertFalse(PengaturBarangSatuan.bolehPasangKlienSinkron(sedangModeLatihan = true, deviceRegistered = false))
        assertFalse(PengaturBarangSatuan.bolehPasangKlienSinkron(sedangModeLatihan = true, deviceRegistered = true))
        assertFalse(PengaturBarangSatuan.bolehPasangKlienSinkron(sedangModeLatihan = false, deviceRegistered = false))
        assertTrue(PengaturBarangSatuan.bolehPasangKlienSinkron(sedangModeLatihan = false, deviceRegistered = true))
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
        val nonaktif = PengaturBarangSatuan.terjemahkanErrorSatuan("satuan 'Karung 25kg' sudah tidak aktif")
        assertTrue(nonaktif.contains("Hapus baris ini"))

        val isiBerubah = PengaturBarangSatuan.terjemahkanErrorSatuan("isi satuan 'Karung' berubah dari 25000 menjadi 20000 milli")
        assertTrue(isiBerubah.contains("tambahkan ulang"))

        val rahasia = PengaturBarangSatuan.terjemahkanErrorSatuan("payload memuat harga_setor")
        assertTrue(rahasia.contains("harga setor"))

        assertEquals(16, PengaturBarangSatuan.uuidKe16Byte().size)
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
