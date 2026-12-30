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
}
