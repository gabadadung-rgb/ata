package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Tes pemformatan tampilan angka untuk layar satuan (PR-2.1).
 *
 * Seluruh tes pembulatan dan perhitungan bisnis (`1,5 x 3.333 = 5.000`,
 * gula `Rp 5.000 = 278 gram`, nominal terlalu kecil = `0 gram`) kini berada
 * di Rust: `crates/ata-ffi/tests/pr2_1_tampilan_thin_ui.rs` dan
 * `crates/ata-core/tests/hitung_satuan_4c1_pr3.rs`.
 */
class HitungSatuanAndroidTest {
    @Test
    fun format_angka_id_memakai_titik_ribuan() {
        assertEquals("5.000", formatAngkaId(5_000L))
        assertEquals("18.000", formatAngkaId(18_000L))
        assertEquals("278", formatAngkaId(278L))
    }
}
