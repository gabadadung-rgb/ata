package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Test

class HitungSatuanAndroidTest {
    @Test
    fun satu_koma_lima_kali_3333_dibulatkan_5000() {
        assertEquals(5_000L, bagiBulatHalfAwayFromZero(1_500L * 3_333L, 1_000L))
    }

    @Test
    fun gula_5000_pada_18000_per_kg_menjadi_278_gram() {
        assertEquals(278L, bagiBulatHalfAwayFromZero(5_000L * 1_000L, 18_000L))
    }

    @Test
    fun nominal_sangat_kecil_menghasilkan_nol_gram() {
        assertEquals(0L, bagiBulatHalfAwayFromZero(1L * 1_000L, 10_000L))
    }

    @Test
    fun format_angka_id_memakai_titik_ribuan() {
        assertEquals("5.000", formatAngkaId(5_000L))
        assertEquals("18.000", formatAngkaId(18_000L))
        assertEquals("278", formatAngkaId(278L))
    }
}
