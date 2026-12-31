package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Tes asap JVM yang memanggil fungsi Rust asli (`ata-core` via `ata-ffi` / UniFFI).
 *
 * Jika `libata_ffi.so` versi host Linux tidak dimuat, tes ini wajib GAGAL
 * (`UnsatisfiedLinkError`), bukan dilewati.
 */
class RustFfiHostSmokeTest {
    @Test
    fun memanggil_rust_ata_ffi_sungguhan_di_jvm() {
        assertEquals("1,5", uniffi.ata_ffi.formatQtyMilliFfi(1_500L))
        assertTrue(uniffi.ata_ffi.validasiInputPinFfi("123456"))
        assertFalse(uniffi.ata_ffi.validasiInputPinFfi("1234567890123"))

        val qr = uniffi.ata_ffi.parseQrDaftarFfi(
            """{"v":1,"url":"https://toko.contoh.id:8443/ata","tenant_id":"01940000-0000-7000-8000-000000000001","code":"0123456789abcdef0123456789abcdef"}""",
        )
        assertEquals(1, qr.versi)
        assertEquals("https://toko.contoh.id:8443/ata", qr.serverUrl)
        assertEquals(16, qr.tenantIdBytes.size)
    }
}
