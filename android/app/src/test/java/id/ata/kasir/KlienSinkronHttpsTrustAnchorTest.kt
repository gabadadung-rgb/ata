package id.ata.kasir

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import java.io.IOException
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.URL
import java.nio.charset.StandardCharsets
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicReference
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import uniffi.ata_ffi.FfiErrorUnduhJaringan

class KlienSinkronHttpsTrustAnchorTest {
    private lateinit var server: HttpServer
    private lateinit var baseUrlHttps: String
    private val tenantId = ByteArray(16) { (it + 1).toByte() }
    private val tenantUuid = KlienSinkronHttps.formatUuidDariBytes(tenantId)!!
    private val storeId = ByteArray(16) { (it + 0x21).toByte() }
    private val deviceId = ByteArray(16) { (it + 0x41).toByte() }
    private val deviceUuid = KlienSinkronHttps.formatUuidDariBytes(deviceId)!!
    private val verifyKeyAsli = ByteArray(32) { (it + 0xA0).toByte() }
    private val verifyKeyHex = KlienSinkronHttps.keHexKecil(verifyKeyAsli)

    private val handlerTrustAnchor = AtomicReference<(HttpExchange) -> Unit> { ex ->
        kirimJson(ex, 200, """{"tenant_id":"$tenantUuid","verify_key_ed25519_hex":"$verifyKeyHex"}""")
    }
    private val handlerDownlink = AtomicReference<(HttpExchange) -> Unit> { ex ->
        kirimBytes(ex, 200, "application/x-protobuf", byteArrayOf(1, 2, 3))
    }
    private val handlerEnroll = AtomicReference<(HttpExchange) -> Unit> { ex ->
        kirimJson(
            ex,
            201,
            """{"device_id":"$deviceUuid","store_id":"21222324-2526-2728-292a-2b2c2d2e2f30","store_code":"T01","device_code":"KSR-01","status":"active","verify_key_ed25519_hex":"$verifyKeyHex"}""",
        )
    }

    @Before
    fun siapkanServer() {
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.executor = Executors.newCachedThreadPool()
        server.createContext("/v1/devices/trust-anchor") { handlerTrustAnchor.get()(it) }
        server.createContext("/v1/sync/downlink") { handlerDownlink.get()(it) }
        server.createContext("/v1/devices/enroll") { handlerEnroll.get()(it) }
        server.start()
        baseUrlHttps = "https://127.0.0.1:${server.address.port}"
    }

    @After
    fun matikanServer() {
        server.stop(0)
    }

    private fun buatKlien(): KlienSinkronHttps =
        KlienSinkronHttps(
            baseUrl = baseUrlHttps,
            timeoutSambungMs = 5_000,
            timeoutBacaMs = 5_000,
            pembuatKoneksi = { url ->
                val urlLokal = URL("http", "127.0.0.1", server.address.port, url.file)
                urlLokal.openConnection() as HttpURLConnection
            },
        )

    private fun kirimJson(ex: HttpExchange, code: Int, body: String) {
        val bytes = body.toByteArray(StandardCharsets.UTF_8)
        ex.responseHeaders.add("Content-Type", "application/json")
        ex.sendResponseHeaders(code, bytes.size.toLong())
        ex.responseBody.use { it.write(bytes) }
    }

    private fun kirimBytes(ex: HttpExchange, code: Int, contentType: String, body: ByteArray) {
        ex.responseHeaders.add("Content-Type", contentType)
        ex.sendResponseHeaders(code, body.size.toLong())
        ex.responseBody.use { it.write(body) }
    }

    @Test
    fun base_url_http_ditolak_karena_wajib_tls() {
        try {
            KlienSinkronHttps("http://127.0.0.1:8443")
            fail("baseUrl http:// wajib ditolak")
        } catch (e: IllegalArgumentException) {
            assertTrue(e.message.orEmpty().contains("https://"))
        }
    }

    @Test
    fun unduh_halaman_mengirim_max_entity_tag_16() {
        val queryTercatat = AtomicReference<String>("")
        handlerDownlink.set { ex ->
            queryTercatat.set(ex.requestURI.query.orEmpty())
            kirimBytes(ex, 200, "application/x-protobuf", byteArrayOf(7, 8, 9))
        }
        val hasil = buatKlien().unduhHalaman(tenantId, storeId, 0L, 100u, null, null)
        assertArrayEquals(byteArrayOf(7, 8, 9), hasil)
        assertTrue(
            "query wajib memuat max_entity_tag=16, aktual: ${queryTercatat.get()}",
            queryTercatat.get().contains("max_entity_tag=16"),
        )
    }

    @Test
    fun trust_anchor_200_cocok_tenant_mengembalikan_32_byte() {
        val queryTercatat = AtomicReference<String>("")
        handlerTrustAnchor.set { ex ->
            queryTercatat.set(ex.requestURI.query.orEmpty())
            kirimJson(ex, 200, """{"tenant_id":"$tenantUuid","verify_key_ed25519_hex":"$verifyKeyHex"}""")
        }
        val hasil = buatKlien().ambilTrustAnchor(tenantId, deviceId)
        assertArrayEquals(verifyKeyAsli, hasil)
        assertTrue(queryTercatat.get().contains("tenant_id=$tenantUuid"))
        assertTrue(queryTercatat.get().contains("device_id=$deviceUuid"))
    }

    @Test
    fun trust_anchor_503_not_configured_diperlakukan_sebagai_null() {
        handlerTrustAnchor.set { ex ->
            kirimJson(ex, 503, """{"error":"TRUST_ANCHOR_NOT_CONFIGURED"}""")
        }
        val hasil = buatKlien().ambilTrustAnchor(tenantId, deviceId)
        assertNull("503 TRUST_ANCHOR_NOT_CONFIGURED wajib mengembalikan null (Ok(None))", hasil)
    }

    @Test
    fun trust_anchor_503_error_lain_dan_500_dan_404_tetap_error() {
        val kasus = listOf(
            503 to """{"error":"DATABASE_BUSY"}""",
            503 to """{}""",
            500 to """{"error":"DATABASE_ERROR"}""",
            404 to """{"error":"DEVICE_NOT_FOUND"}""",
        )
        for ((kode, body) in kasus) {
            handlerTrustAnchor.set { ex -> kirimJson(ex, kode, body) }
            try {
                buatKlien().ambilTrustAnchor(tenantId, deviceId)
                fail("HTTP $kode ($body) wajib melempar FfiErrorUnduhJaringan.Sementara")
            } catch (_: FfiErrorUnduhJaringan.Sementara) {
                // sesuai harapan
            }
        }
    }

    @Test
    fun trust_anchor_gangguan_jaringan_tetap_error() {
        val klien = KlienSinkronHttps(
            baseUrl = baseUrlHttps,
            timeoutSambungMs = 5_000,
            timeoutBacaMs = 5_000,
            pembuatKoneksi = { throw IOException("koneksi TLS putus") },
        )
        try {
            klien.ambilTrustAnchor(tenantId, deviceId)
            fail("gangguan jaringan wajib melempar FfiErrorUnduhJaringan.Sementara")
        } catch (e: FfiErrorUnduhJaringan.Sementara) {
            assertTrue(e.message.orEmpty().contains("koneksi TLS putus"))
        }
    }

    @Test
    fun trust_anchor_tenant_lain_dan_hex_rusak_ditolak() {
        val tenantLain = "99999999-9999-9999-9999-999999999999"
        handlerTrustAnchor.set { ex ->
            kirimJson(ex, 200, """{"tenant_id":"$tenantLain","verify_key_ed25519_hex":"$verifyKeyHex"}""")
        }
        try {
            buatKlien().ambilTrustAnchor(tenantId, deviceId)
            fail("balasan tenant lain wajib ditolak")
        } catch (e: FfiErrorUnduhJaringan.Sementara) {
            assertTrue(e.message.orEmpty().contains("tenant_id"))
        }

        handlerTrustAnchor.set { ex ->
            kirimJson(ex, 200, """{"tenant_id":"$tenantUuid","verify_key_ed25519_hex":"bukan-hex"}""")
        }
        try {
            buatKlien().ambilTrustAnchor(tenantId, deviceId)
            fail("hex rusak wajib ditolak")
        } catch (_: FfiErrorUnduhJaringan.Sementara) {
            // sesuai harapan
        }
    }

    @Test
    fun enroll_memparse_verify_key_opsional_bila_ada_dan_null_bila_kosong() {
        val balasanAda = buatKlien().daftarPerangkat(
            tenantId = tenantUuid,
            enrollmentCode = "0123456789abcdef0123456789abcdef",
            publicKey = ByteArray(32) { 0x11 },
            proofSignature = ByteArray(64) { 0x22 },
        )
        assertArrayEquals(verifyKeyAsli, balasanAda.verifyKeyEd25519)

        handlerEnroll.set { ex ->
            kirimJson(
                ex,
                201,
                """{"device_id":"$deviceUuid","store_id":"21222324-2526-2728-292a-2b2c2d2e2f30","store_code":"T01","device_code":"KSR-01","status":"active"}""",
            )
        }
        val balasanKosong = buatKlien().daftarPerangkat(
            tenantId = tenantUuid,
            enrollmentCode = "0123456789abcdef0123456789abcdef",
            publicKey = ByteArray(32) { 0x11 },
            proofSignature = ByteArray(64) { 0x22 },
        )
        assertNull(balasanKosong.verifyKeyEd25519)
    }
}
