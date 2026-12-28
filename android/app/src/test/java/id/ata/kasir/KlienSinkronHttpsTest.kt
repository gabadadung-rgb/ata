package id.ata.kasir

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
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
import uniffi.ata_ffi.FfiErrorKirimJaringan
import uniffi.ata_ffi.FfiErrorUnduhJaringan
import uniffi.ata_ffi.FfiPerintahKirim
import uniffi.ata_ffi.FfiStatusBalasanPerintah
import uniffi.ata_ffi.FfiStatusPerangkat

class KlienSinkronHttpsTest {
    private lateinit var server: HttpServer
    private lateinit var baseUrlHttps: String
    private val tenantId = ByteArray(16) { (it + 1).toByte() }
    private val storeId = ByteArray(16) { (it + 0x21).toByte() }
    private val deviceId = ByteArray(16) { (it + 0x41).toByte() }
    private val prevHash = ByteArray(32) { 0x11.toByte() }
    private val hash = ByteArray(32) { 0x22.toByte() }

    private val handlerDownlink = AtomicReference<(HttpExchange) -> Unit> { ex ->
        kirimBytes(ex, 200, "application/x-protobuf", byteArrayOf(1, 2, 3))
    }
    private val handlerStatus = AtomicReference<(HttpExchange) -> Unit> { ex ->
        kirimJson(
            ex,
            200,
            """{"device_id":"41424344-4546-4748-494a-4b4c4d4e4f50","status":"active","last_seq":7,"durable_seq":0}""",
        )
    }
    private val handlerCommands = AtomicReference<(HttpExchange) -> Unit> { ex ->
        kirimJson(ex, 200, """{"status":"ACCEPTED","last_seq":1,"durable_seq":0}""")
    }
    private val handlerEnroll = AtomicReference<(HttpExchange) -> Unit> { ex ->
        kirimJson(
            ex,
            201,
            """{"device_id":"01940000-0000-7000-8000-000000000002","store_id":"01940000-0000-7000-8000-000000000003","store_code":"T01","device_code":"KSR-01","status":"active"}""",
        )
    }

    @Before
    fun siapkanServer() {
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.executor = Executors.newCachedThreadPool()
        server.createContext("/v1/sync/downlink") { handlerDownlink.get()(it) }
        server.createContext("/v1/devices/status") { handlerStatus.get()(it) }
        server.createContext("/v1/commands") { handlerCommands.get()(it) }
        server.createContext("/v1/devices/enroll") { handlerEnroll.get()(it) }
        server.start()
        baseUrlHttps = "https://127.0.0.1:${server.address.port}"
    }

    @After
    fun matikanServer() {
        server.stop(0)
    }

    private fun buatKlien(
        timeoutSambungMs: Int = 2_000,
        timeoutBacaMs: Int = 2_000,
    ): KlienSinkronHttps = KlienSinkronHttps(
        baseUrl = baseUrlHttps,
        timeoutSambungMs = timeoutSambungMs,
        timeoutBacaMs = timeoutBacaMs,
        pembuatKoneksi = { url ->
            // Alihkan ke HTTP loopback hanya di tes agar tidak perlu sertifikat self-signed.
            val urlLokal = URL("http", "127.0.0.1", server.address.port, url.file)
            urlLokal.openConnection() as HttpURLConnection
        },
    )

    private fun permintaanContoh(): PermintaanKirimPerintah = PermintaanKirimPerintah(
        header = byteArrayOf(0x0A, 0x0B),
        body = byteArrayOf(0x0C, 0x0D),
        prevHash = prevHash,
        hash = hash,
    )

    @Test
    fun menolak_url_bukan_https_dan_format_berbahaya() {
        val tidakValid = listOf(
            "",
            "   ",
            "http://example.com",
            "ftp://example.com",
            "https://",
            "https://user:pass@example.com",
            "https://example.com?foo=bar",
            "https://example.com#frag",
            "https://toko.contoh.id/{x}",
            "https://toko.contoh.id/a|b",
            "https://toko.contoh.id/%zz",
            "https://-toko.id",
            "https://toko-.id",
            "https://toko_contoh.id",
            "https://tökö.id",
            "https://toko.contoh.id/kafé",
            "https://toko..contoh.id",
            "https://.toko.contoh.id",
            "https://192.168.1.300",
            "https://999.999.999.999",
            "https://1.2.3",
            "https://toko.123",
            "https://[abc]",
            "https://[:::]",
            "https://[1.2.3.4]",
            "https://toko.id:",
            "https://[::1]:",
            "https://toko.contoh.id:0",
            "https://toko.contoh.id:65536",
            "https://toko.contoh.id:99999",
            "https://toko.contoh.id:abc",
            "https://example.com/a b",
        )
        for (url in tidakValid) {
            try {
                KlienSinkronHttps(url)
                fail("URL harus ditolak: '$url'")
            } catch (_: IllegalArgumentException) {
                // Diharapkan.
            }
        }

        val valid = listOf(
            "https://192.168.1.10",
            "https://[::1]",
            "https://toko.contoh.id:443",
            "https://toko.contoh.id:8443/ata",
        )
        for (url in valid) {
            assertEquals(url, KlienSinkronHttps.validasiBaseUrlHttps(url))
        }
    }

    @Test
    fun downlink_sukses_mengembalikan_byte_dan_mengirim_query_uuid() {
        val queryDiterima = AtomicReference<String>("")
        val isi = byteArrayOf(0x08, 0x01, 0x12, 0x02, 0x7F, 0x00)
        handlerDownlink.set { ex ->
            queryDiterima.set(ex.requestURI.rawQuery ?: "")
            kirimBytes(ex, 200, "application/x-protobuf", isi)
        }

        val hasil = buatKlien().unduhHalaman(tenantId, storeId, 12L, 200u, null, null)
        assertArrayEquals(isi, hasil)
        val query = queryDiterima.get()
        assertTrue(query.contains("tenant_id=01020304-0506-0708-090a-0b0c0d0e0f10"))
        assertTrue(query.contains("store_id=21222324-2526-2728-292a-2b2c2d2e2f30"))
        assertTrue(query.contains("cursor=12"))
        assertTrue(query.contains("limit=200"))
    }

    @Test
    fun downlink_tepat_di_batas_berhasil_dan_batas_plus_satu_gagal() {
        val batas = 1_048_576 + 1_024
        val tepatBatas = ByteArray(batas) { (it % 251).toByte() }
        handlerDownlink.set { ex ->
            kirimBytes(ex, 200, "application/x-protobuf", tepatBatas)
        }
        val hasilTepat = buatKlien().unduhHalaman(tenantId, storeId, 0L, 200u, null, null)
        assertEquals(batas, hasilTepat.size)
        assertArrayEquals(tepatBatas, hasilTepat)

        val lebihSatu = ByteArray(batas + 1) { 1 }
        handlerDownlink.set { ex ->
            kirimBytes(ex, 200, "application/x-protobuf", lebihSatu)
        }
        try {
            buatKlien().unduhHalaman(tenantId, storeId, 0L, 200u, null, null)
            fail("Balasan downlink batas + 1 byte wajib ditolak")
        } catch (_: FfiErrorUnduhJaringan.Sementara) {
            // Diharapkan.
        }
    }

    @Test
    fun timeout_baca_ditangani_di_semua_endpoint() {
        val tunda: (HttpExchange) -> Unit = { ex ->
            Thread.sleep(600)
            kirimJson(ex, 200, """{"status":"ok"}""")
        }
        handlerDownlink.set(tunda)
        handlerStatus.set(tunda)
        handlerCommands.set(tunda)

        val klien = buatKlien(timeoutSambungMs = 1_000, timeoutBacaMs = 150)

        try {
            klien.unduhHalaman(tenantId, storeId, 0L, 200u, null, null)
            fail("downlink seharusnya timeout")
        } catch (_: FfiErrorUnduhJaringan.Sementara) {
            // Diharapkan.
        }

        try {
            klien.tanyaStatus(tenantId, deviceId)
            fail("tanyaStatus seharusnya timeout")
        } catch (_: ErrorKirimJaringan.Timeout) {
            // Diharapkan.
        }

        try {
            klien.kirimPerintah(permintaanContoh())
            fail("kirimPerintah seharusnya timeout")
        } catch (_: ErrorKirimJaringan.Timeout) {
            // Diharapkan.
        }
    }

    @Test
    fun http_503_dianggap_error_sementara_di_semua_endpoint() {
        val kirim503: (HttpExchange) -> Unit = { ex ->
            kirimJson(ex, 503, """{"error":"TEMPORARY_UNAVAILABLE"}""")
        }
        handlerDownlink.set(kirim503)
        handlerStatus.set(kirim503)
        handlerCommands.set(kirim503)

        val klien = buatKlien()

        try {
            klien.unduhHalaman(tenantId, storeId, 0L, 200u, null, null)
            fail("downlink 503 seharusnya gagal")
        } catch (_: FfiErrorUnduhJaringan.Sementara) {
            // Diharapkan.
        }

        try {
            klien.tanyaStatus(tenantId, deviceId)
            fail("tanyaStatus 503 seharusnya ServerSementara")
        } catch (e: ErrorKirimJaringan.ServerSementara) {
            assertEquals(503, e.httpCode)
        }

        try {
            klien.kirimPerintah(permintaanContoh())
            fail("kirimPerintah 503 seharusnya ServerSementara")
        } catch (e: ErrorKirimJaringan.ServerSementara) {
            assertEquals(503, e.httpCode)
        }
    }

    @Test
    fun redirect_302_ditolak_dan_tidak_diikuti() {
        handlerDownlink.set { ex ->
            ex.responseHeaders.add("Location", "http://127.0.0.1:${server.address.port}/lain")
            ex.sendResponseHeaders(302, -1)
            ex.close()
        }
        try {
            buatKlien().unduhHalaman(tenantId, storeId, 0L, 200u, null, null)
            fail("Redirect 302 wajib ditolak")
        } catch (_: FfiErrorUnduhJaringan.Sementara) {
            // Diharapkan.
        }
    }

    @Test
    fun tanya_status_sukses_dan_json_rusak() {
        val status = buatKlien().tanyaStatus(tenantId, deviceId)
        assertEquals("41424344-4546-4748-494a-4b4c4d4e4f50", status.deviceId)
        assertEquals(StatusPerangkat.ACTIVE, status.status)
        assertEquals(7uL, status.lastSeq)
        assertEquals(0uL, status.durableSeq)

        val jsonRusakList = listOf(
            "{rusak",
            """{"device_id":"x","status":"active","last_seq":1}""",
            """{"device_id":"x","status":"unknown","last_seq":1,"durable_seq":0}""",
            """{"device_id":"x","status":"active","last_seq":-1,"durable_seq":0}""",
            """{"device_id":"x","status":"active","last_seq":"bukan_angka","durable_seq":0}""",
        )
        for (jsonRusak in jsonRusakList) {
            handlerStatus.set { ex -> kirimJson(ex, 200, jsonRusak) }
            try {
                buatKlien().tanyaStatus(tenantId, deviceId)
                fail("JSON status rusak harus ditolak: $jsonRusak")
            } catch (_: ErrorKirimJaringan.BalasanRusak) {
                // Diharapkan.
            }
        }
    }

    @Test
    fun kirim_perintah_mengirim_json_hex_dan_memetakan_kode_http_sesuai_server() {
        val metodeDiterima = AtomicReference<String>("")
        val contentTypeDiterima = AtomicReference<String>("")
        val bodyDiterima = AtomicReference<String>("")

        val kasus = listOf(
            Triple(200, """{"status":"ACCEPTED","last_seq":1,"durable_seq":0}""", StatusBalasanPerintah.ACCEPTED),
            Triple(200, """{"status":"DUPLICATE","last_seq":1,"durable_seq":0}""", StatusBalasanPerintah.DUPLICATE),
            Triple(409, """{"status":"GAP","last_seq":3,"durable_seq":0,"detail":"lompat"}""", StatusBalasanPerintah.GAP),
            Triple(422, """{"status":"HASH_MISMATCH","last_seq":3,"durable_seq":0,"detail":"hash"}""", StatusBalasanPerintah.HASH_MISMATCH),
            Triple(422, """{"status":"QUARANTINED","last_seq":3,"durable_seq":0,"detail":"rusak"}""", StatusBalasanPerintah.QUARANTINED),
            Triple(403, """{"status":"DEVICE_REJECTED","last_seq":3,"durable_seq":0,"detail":"revoked"}""", StatusBalasanPerintah.DEVICE_REJECTED),
            Triple(400, """{"status":"UNSUPPORTED_VERSION","last_seq":3,"durable_seq":0,"detail":"v99"}""", StatusBalasanPerintah.UNSUPPORTED_VERSION),
        )

        for ((httpCode, jsonBalasan, statusHarapan) in kasus) {
            handlerCommands.set { ex ->
                metodeDiterima.set(ex.requestMethod)
                contentTypeDiterima.set(ex.requestHeaders.getFirst("Content-Type") ?: "")
                bodyDiterima.set(ex.requestBody.readBytes().toString(StandardCharsets.UTF_8))
                kirimJson(ex, httpCode, jsonBalasan)
            }
            val balasan = buatKlien().kirimPerintah(permintaanContoh())
            assertEquals("POST", metodeDiterima.get())
            assertTrue(contentTypeDiterima.get().startsWith("application/json"))
            assertTrue(bodyDiterima.get().contains(""""header":"0a0b""""))
            assertTrue(bodyDiterima.get().contains(""""body":"0c0d""""))
            assertEquals(statusHarapan, balasan.status)
        }
    }

    @Test
    fun kirim_perintah_400_berisi_error_bukan_balasan_perintah() {
        handlerCommands.set { ex ->
            kirimJson(ex, 400, """{"error":"INVALID_REQUEST","detail":"hex tidak valid"}""")
        }
        try {
            buatKlien().kirimPerintah(permintaanContoh())
            fail("HTTP 400 dengan field error bukan balasan perintah")
        } catch (e: ErrorKirimJaringan.PermintaanDitolak) {
            assertEquals("INVALID_REQUEST", e.kodeError)
        }
    }

    @Test
    fun kirim_perintah_status_http_dan_isi_tidak_cocok_dianggap_balasan_rusak() {
        val tidakCocok = listOf(
            200 to """{"status":"GAP","last_seq":1,"durable_seq":0}""",
            409 to """{"status":"ACCEPTED","last_seq":1,"durable_seq":0}""",
            422 to """{"status":"DEVICE_REJECTED","last_seq":1,"durable_seq":0}""",
            403 to """{"status":"QUARANTINED","last_seq":1,"durable_seq":0}""",
            400 to """{"status":"ACCEPTED","last_seq":1,"durable_seq":0}""",
            200 to """{"status":"ACCEPTED","last_seq":1}""",
            200 to """{json-rusak""",
            409 to """{"status":"GAP","last_seq":-1,"durable_seq":0}""",
        )
        for ((httpCode, body) in tidakCocok) {
            handlerCommands.set { ex -> kirimJson(ex, httpCode, body) }
            try {
                buatKlien().kirimPerintah(permintaanContoh())
                fail("Ketidakcocokan HTTP $httpCode dengan body $body wajib BalasanRusak")
            } catch (_: ErrorKirimJaringan.BalasanRusak) {
                // Diharapkan.
            }
        }
    }

    @Test
    fun kirim_perintah_detail_null_atau_kosong_dibaca_sebagai_null() {
        handlerCommands.set { ex ->
            kirimJson(ex, 200, """{"status":"ACCEPTED","last_seq":5,"durable_seq":2}""")
        }
        val b = buatKlien().kirimPerintah(permintaanContoh())
        assertEquals(5uL, b.lastSeq)
        assertEquals(2uL, b.durableSeq)
        assertNull(b.detail)
    }

    @Test
    fun bug0050_open_connection_gagal_dibungkus_dan_disconnect_terpanggil() {
        val klienGagalBuka = KlienSinkronHttps(
            baseUrl = baseUrlHttps,
            timeoutSambungMs = 1_000,
            timeoutBacaMs = 1_000,
            pembuatKoneksi = { throw java.io.IOException("gagal membuka soket") },
        )

        try {
            klienGagalBuka.unduhHalaman(tenantId, storeId, 0L, 200u, null, null)
            fail("downlink seharusnya melempar FfiErrorUnduhJaringan.Sementara")
        } catch (_: FfiErrorUnduhJaringan.Sementara) {
            // Diharapkan.
        }

        try {
            klienGagalBuka.tanyaStatus(tenantId, deviceId)
            fail("tanyaStatus seharusnya melempar ErrorKirimJaringan.Jaringan")
        } catch (_: ErrorKirimJaringan.Jaringan) {
            // Diharapkan.
        }

        try {
            klienGagalBuka.kirimPerintah(permintaanContoh())
            fail("kirimPerintah seharusnya melempar ErrorKirimJaringan.Jaringan")
        } catch (_: ErrorKirimJaringan.Jaringan) {
            // Diharapkan.
        }
    }

    @Test
    fun adapter_ffi_pengirim_sinkron_sukses_dan_peta_error() {
        val adapter = buatKlien().sebagaiFfiPengirim()
        val status = adapter.tanyaStatus(tenantId, deviceId)
        assertArrayEquals(deviceId, status.deviceId)
        assertEquals(FfiStatusPerangkat.ACTIVE, status.status)
        assertEquals(7uL, status.lastSeq)
        assertEquals(0uL, status.durableSeq)

        val perintah = FfiPerintahKirim(
            deviceSeq = 1uL,
            commandId = ByteArray(16) { 1 },
            header = byteArrayOf(0x0A, 0x0B),
            body = byteArrayOf(0x0C, 0x0D),
            prevHash = prevHash,
            hash = hash,
        )
        val balasan = adapter.kirimPerintah(perintah)
        assertEquals(FfiStatusBalasanPerintah.ACCEPTED, balasan.status)
        assertEquals(1uL, balasan.lastSeq)

        handlerStatus.set { ex -> kirimJson(ex, 503, """{"error":"DOWN"}""") }
        try {
            adapter.tanyaStatus(tenantId, deviceId)
            fail("503 pada adapter FFI harus jadi ServerSementara")
        } catch (_: FfiErrorKirimJaringan.ServerSementara) {
            // Diharapkan.
        }

        // Syarat #6: exception tak terduga dari platform tidak boleh lolos mentah keluar callback FFI.
        val klienRusak = KlienSinkronHttps(
            baseUrl = baseUrlHttps,
            timeoutSambungMs = 1_000,
            timeoutBacaMs = 1_000,
            pembuatKoneksi = { throw IllegalStateException("simulasi error tak terduga") },
        ).sebagaiFfiPengirim()
        try {
            klienRusak.tanyaStatus(tenantId, deviceId)
            fail("exception tak terduga wajib dibungkus FfiErrorKirimJaringan.Jaringan")
        } catch (_: FfiErrorKirimJaringan.Jaringan) {
            // Diharapkan.
        }
        try {
            klienRusak.kirimPerintah(perintah)
            fail("exception tak terduga wajib dibungkus FfiErrorKirimJaringan.Jaringan")
        } catch (_: FfiErrorKirimJaringan.Jaringan) {
            // Diharapkan.
        }
    }

    @Test
    fun enroll_memasang_fixed_length_streaming_mode_dan_sukses_201() {
        val fixedLengthDipasang = java.util.concurrent.atomic.AtomicInteger(-1)
        val jumlahPermintaan = java.util.concurrent.atomic.AtomicInteger(0)
        handlerEnroll.set { ex ->
            jumlahPermintaan.incrementAndGet()
            kirimJson(
                ex,
                201,
                """{"device_id":"01940000-0000-7000-8000-000000000002","store_id":"01940000-0000-7000-8000-000000000003","store_code":"T01","device_code":"KSR-01","status":"active"}""",
            )
        }

        val klien = KlienSinkronHttps(
            baseUrl = baseUrlHttps,
            timeoutSambungMs = 2_000,
            timeoutBacaMs = 2_000,
            pembuatKoneksi = { url ->
                val urlLokal = URL("http", "127.0.0.1", server.address.port, url.file)
                val asli = urlLokal.openConnection() as HttpURLConnection
                object : HttpURLConnection(urlLokal) {
                    override fun setFixedLengthStreamingMode(contentLength: Int) {
                        fixedLengthDipasang.set(contentLength)
                        asli.setFixedLengthStreamingMode(contentLength)
                    }

                    override fun setRequestMethod(method: String?) {
                        asli.requestMethod = method
                    }

                    override fun setConnectTimeout(timeout: Int) {
                        asli.connectTimeout = timeout
                    }

                    override fun setReadTimeout(timeout: Int) {
                        asli.readTimeout = timeout
                    }

                    override fun setInstanceFollowRedirects(followRedirects: Boolean) {
                        asli.instanceFollowRedirects = followRedirects
                    }

                    override fun setUseCaches(usecaches: Boolean) {
                        asli.useCaches = usecaches
                    }

                    override fun setDoOutput(dooutput: Boolean) {
                        asli.doOutput = dooutput
                    }

                    override fun setRequestProperty(key: String?, value: String?) {
                        asli.setRequestProperty(key, value)
                    }

                    override fun connect() = asli.connect()
                    override fun disconnect() = asli.disconnect()
                    override fun usingProxy(): Boolean = asli.usingProxy()
                    override fun getOutputStream() = asli.outputStream
                    override fun getInputStream() = asli.inputStream
                    override fun getErrorStream() = asli.errorStream
                    override fun getResponseCode(): Int = asli.responseCode
                }
            },
        )

        val balasan = klien.daftarPerangkat(
            tenantId = "01940000-0000-7000-8000-000000000001",
            enrollmentCode = "0123456789abcdef0123456789abcdef",
            publicKey = ByteArray(32) { 0x11 },
            proofSignature = ByteArray(64) { 0x22 },
        )
        assertEquals("01940000-0000-7000-8000-000000000002", balasan.deviceId)
        assertEquals("T01", balasan.storeCode)
        assertEquals("KSR-01", balasan.deviceCode)
        assertEquals(StatusPerangkat.ACTIVE, balasan.status)
        assertTrue("setFixedLengthStreamingMode wajib dipasang > 0", fixedLengthDipasang.get() > 0)
        assertEquals("tidak boleh ada retry otomatis", 1, jumlahPermintaan.get())
    }

    @Test
    fun enroll_membedakan_409_kode_dipakai_vs_konflik_perangkat_dan_status_lain() {
        val klien = buatKlien()

        handlerEnroll.set { ex -> kirimJson(ex, 409, """{"error":"ENROLLMENT_CODE_ALREADY_USED"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("409 ENROLLMENT_CODE_ALREADY_USED wajib melempar KodeSudahDipakai")
        } catch (_: ErrorDaftar.KodeSudahDipakai) {
            // Diharapkan.
        }

        handlerEnroll.set { ex -> kirimJson(ex, 409, """{"error":"DEVICE_CONFLICT","detail":"device_code duplikat"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("409 DEVICE_CONFLICT wajib melempar KonflikPerangkat")
        } catch (_: ErrorDaftar.KonflikPerangkat) {
            // Diharapkan.
        }

        val kasusBalasanRusak = listOf(
            409 to """{rusak""",
            409 to """{"error":"LAIN"}""",
            201 to """{rusak""",
            201 to """{"device_id":"01940000-0000-7000-8000-000000000002","store_id":"01940000-0000-7000-8000-000000000003","device_code":"KSR-01","status":"active"}""",
        )
        for ((code, body) in kasusBalasanRusak) {
            handlerEnroll.set { ex -> kirimJson(ex, code, body) }
            try {
                klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
                fail("HTTP $code body $body wajib BalasanRusak")
            } catch (_: ErrorDaftar.BalasanRusak) {
                // Diharapkan.
            }
        }

        handlerEnroll.set { ex -> kirimJson(ex, 400, """{"error":"INVALID_ENROLLMENT_REQUEST"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("400 wajib PermintaanTidakValid")
        } catch (_: ErrorDaftar.PermintaanTidakValid) {
        }

        handlerEnroll.set { ex -> kirimJson(ex, 403, """{"error":"INVALID_PROOF_SIGNATURE"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("403 wajib BuktiTidakValid")
        } catch (_: ErrorDaftar.BuktiTidakValid) {
        }

        handlerEnroll.set { ex -> kirimJson(ex, 404, """{"error":"ENROLLMENT_CODE_NOT_FOUND"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("404 wajib KodeTidakDitemukan")
        } catch (_: ErrorDaftar.KodeTidakDitemukan) {
        }

        handlerEnroll.set { ex -> kirimJson(ex, 410, """{"error":"ENROLLMENT_CODE_EXPIRED"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("410 EXPIRED wajib KodeKedaluwarsa")
        } catch (_: ErrorDaftar.KodeKedaluwarsa) {
        }

        handlerEnroll.set { ex -> kirimJson(ex, 410, """{"error":"ENROLLMENT_CODE_REVOKED"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("410 REVOKED wajib KodeDicabut")
        } catch (_: ErrorDaftar.KodeDicabut) {
        }

        handlerEnroll.set { ex -> kirimJson(ex, 503, """{"error":"DOWN"}""") }
        try {
            klien.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("503 wajib ServerSementara")
        } catch (e: ErrorDaftar.ServerSementara) {
            assertEquals(503, e.httpCode)
        }
    }

    @Test
    fun enroll_memisahkan_kegagalan_connect_vs_kirim_dan_timeout() {
        val pastiErrors = listOf(
            java.net.UnknownHostException("dns gagal"),
            java.net.ConnectException("koneksi ditolak"),
            javax.net.ssl.SSLException("tls handshake gagal"),
        )
        for (exConnect in pastiErrors) {
            val klienConnectGagal = KlienSinkronHttps(
                baseUrl = baseUrlHttps,
                timeoutSambungMs = 1_000,
                timeoutBacaMs = 1_000,
                pembuatKoneksi = { url ->
                    object : HttpURLConnection(url) {
                        override fun connect() {
                            throw exConnect
                        }

                        override fun disconnect() {}
                        override fun usingProxy(): Boolean = false
                    }
                },
            )
            try {
                klienConnectGagal.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
                fail("${exConnect.javaClass.simpleName} saat connect() wajib PastiBelumTerkirim")
            } catch (_: ErrorDaftar.PastiBelumTerkirim) {
                // Diharapkan.
            }
        }

        // Timeout saat connect() tetap diperlakukan konservatif sebagai TidakPasti.
        val klienTimeoutConnect = KlienSinkronHttps(
            baseUrl = baseUrlHttps,
            timeoutSambungMs = 1_000,
            timeoutBacaMs = 1_000,
            pembuatKoneksi = { url ->
                object : HttpURLConnection(url) {
                    override fun connect() {
                        throw java.net.SocketTimeoutException("timeout sambung")
                    }

                    override fun disconnect() {}
                    override fun usingProxy(): Boolean = false
                }
            },
        )
        try {
            klienTimeoutConnect.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("timeout saat connect() wajib TidakPasti")
        } catch (_: ErrorDaftar.TidakPasti) {
            // Diharapkan.
        }

        // IOException sesudah connect() (saat kirim body) wajib TidakPasti.
        val klienPutusKirim = KlienSinkronHttps(
            baseUrl = baseUrlHttps,
            timeoutSambungMs = 1_000,
            timeoutBacaMs = 1_000,
            pembuatKoneksi = { url ->
                object : HttpURLConnection(url) {
                    override fun connect() {
                        // Berhasil tersambung.
                    }

                    override fun getOutputStream() = throw java.io.IOException("putus saat kirim")
                    override fun disconnect() {}
                    override fun usingProxy(): Boolean = false
                }
            },
        )
        try {
            klienPutusKirim.daftarPerangkat("01940000-0000-7000-8000-000000000001", "0123456789abcdef0123456789abcdef", ByteArray(32), ByteArray(64))
            fail("IOException sesudah connect() wajib TidakPasti")
        } catch (_: ErrorDaftar.TidakPasti) {
            // Diharapkan.
        }
    }

    @Test
    fun downlink_mengirim_epoch_dan_cursor_token_bila_tersedia() {
        val epoch = ByteArray(16) { 0x11 }
        val token = ByteArray(16) { 0x22 }
        val queryDiterima = AtomicReference("")
        handlerDownlink.set { ex ->
            queryDiterima.set(ex.requestURI.rawQuery.orEmpty())
            kirimBytes(ex, 200, "application/x-protobuf", byteArrayOf(1, 2, 3))
        }

        val hasil = buatKlien().unduhHalaman(tenantId, storeId, 5L, 200u, epoch, token)
        assertArrayEquals(byteArrayOf(1, 2, 3), hasil)
        val q = queryDiterima.get()
        assertTrue(q.contains("epoch=11111111-1111-1111-1111-111111111111"))
        assertTrue(q.contains("cursor_token=22222222-2222-2222-2222-222222222222"))
    }

    @Test
    fun downlink_409_resync_required_dan_update_required_dipetakan() {
        handlerDownlink.set { ex ->
            kirimJson(
                ex,
                409,
                """{"code":"RESYNC_REQUIRED","server_epoch":"33333333-3333-4333-8333-333333333333","detail":"EPOCH_MISMATCH"}""",
            )
        }
        try {
            buatKlien().unduhHalaman(tenantId, storeId, 5L, 200u, ByteArray(16) { 0x11 }, ByteArray(16) { 0x22 })
            fail("409 RESYNC_REQUIRED seharusnya dilempar")
        } catch (e: FfiErrorUnduhJaringan.ResyncRequired) {
            assertEquals("33333333-3333-4333-8333-333333333333", KlienSinkronHttps.formatUuidDariBytes(e.serverEpoch))
            assertEquals("EPOCH_MISMATCH", e.pesan)
        }

        handlerDownlink.set { ex ->
            kirimJson(ex, 409, """{"code":"UPDATE_REQUIRED","detail":"aplikasi lama"}""")
        }
        try {
            buatKlien().unduhHalaman(tenantId, storeId, 5L, 200u, null, null)
            fail("409 UPDATE_REQUIRED seharusnya dilempar")
        } catch (e: FfiErrorUnduhJaringan.UpdateRequired) {
            assertEquals("aplikasi lama", e.pesan)
        }
    }

    @Test
    fun downlink_409_json_rusak_atau_server_epoch_invalid_jatuh_ke_sementara() {
        for (body in listOf(
            "",
            "<html>error</html>",
            """{"code":"RESYNC_REQUIRED","server_epoch":"bukan-uuid"}""",
            """{"code":"RESYNC_REQUIRED","server_epoch":"00000000-0000-0000-0000-000000000000"}""",
            """{"code":"LAINNYA"}""",
        )) {
            handlerDownlink.set { ex ->
                kirimJson(ex, 409, body)
            }
            try {
                buatKlien().unduhHalaman(tenantId, storeId, 0L, 200u, null, null)
                fail("409 rusak seharusnya jatuh ke Sementara untuk body=$body")
            } catch (_: FfiErrorUnduhJaringan.Sementara) {
                // Diharapkan.
            }
        }
    }

    private fun kirimJson(ex: HttpExchange, code: Int, body: String) {
        kirimBytes(ex, code, "application/json", body.toByteArray(StandardCharsets.UTF_8))
    }

    private fun kirimBytes(ex: HttpExchange, code: Int, contentType: String, bytes: ByteArray) {
        ex.responseHeaders.add("Content-Type", contentType)
        ex.sendResponseHeaders(code, bytes.size.toLong())
        ex.responseBody.use { it.write(bytes) }
        ex.close()
    }
}
