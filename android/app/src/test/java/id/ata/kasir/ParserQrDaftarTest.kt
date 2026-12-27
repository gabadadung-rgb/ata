package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class ParserQrDaftarTest {
    private val tenantValid = "01940000-0000-7000-8000-000000000001"
    private val codeValid = "0123456789abcdef0123456789abcdef"

    @Test
    fun parse_json_valid_dengan_path_dan_port() {
        val raw = """{"v":1,"url":"https://toko.contoh.id:8443/ata/","tenant_id":"$tenantValid","code":"$codeValid"}"""
        val hasil = ParserQrDaftar.parse(raw)
        assertEquals(1, hasil.versi)
        assertEquals("https://toko.contoh.id:8443/ata", hasil.serverUrl)
        assertEquals(tenantValid, hasil.tenantId)
        assertEquals(16, hasil.tenantIdBytes.size)
        assertEquals(codeValid, hasil.enrollmentCode)
    }

    @Test
    fun tolak_format_rusak_versi_salah_non_https_port_salah_dan_ukuran_berlebih() {
        val kasusBuruk = listOf(
            "",
            "   ",
            "{rusak",
            "[]",
            """{"v":2,"url":"https://toko.id","tenant_id":"$tenantValid","code":"$codeValid"}""",
            """{"v":1,"url":"http://toko.id","tenant_id":"$tenantValid","code":"$codeValid"}""",
            """{"v":1,"url":"https://toko.id:","tenant_id":"$tenantValid","code":"$codeValid"}""",
            """{"v":1,"url":"https://[::1]:","tenant_id":"$tenantValid","code":"$codeValid"}""",
            """{"v":1,"url":"https://toko.id:0","tenant_id":"$tenantValid","code":"$codeValid"}""",
            """{"v":1,"url":"https://toko.id:65536","tenant_id":"$tenantValid","code":"$codeValid"}""",
            """{"v":1,"url":"https://toko.id","tenant_id":"bukan-uuid","code":"$codeValid"}""",
            """{"v":1,"url":"https://toko.id","tenant_id":"$tenantValid","code":"abcd"}""",
            """{"v":1,"url":"https://toko.id","tenant_id":"$tenantValid","code":"${"z".repeat(32)}"}""",
            """{"v":1,"url":"https://toko.id","tenant_id":"$tenantValid"}""",
            """{"v":1,"url":"https://toko.id","tenant_id":"$tenantValid","code":"$codeValid"}""" + "\n",
            """{"v":1,"url":"https://toko.id/${"a".repeat(1_025)}","tenant_id":"$tenantValid","code":"$codeValid"}""",
        )

        for (input in kasusBuruk) {
            try {
                ParserQrDaftar.parse(input)
                fail("Input harus ditolak: ${input.take(80)}")
            } catch (e: IllegalArgumentException) {
                assertTrue(
                    "pesan error tidak boleh membocorkan kode daftar",
                    !e.message.orEmpty().contains(codeValid),
                )
            }
        }
    }
}
