package id.ata.kasir

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.math.BigInteger
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException
import java.nio.charset.StandardCharsets
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLException
import org.json.JSONException
import org.json.JSONObject
import uniffi.ata_ffi.FfiBalasanKirim
import uniffi.ata_ffi.FfiBalasanStatusServer
import uniffi.ata_ffi.FfiErrorKirimJaringan
import uniffi.ata_ffi.FfiErrorUnduhJaringan
import uniffi.ata_ffi.FfiPengirimSinkron
import uniffi.ata_ffi.FfiPengunduhSinkron
import uniffi.ata_ffi.FfiPerintahKirim
import uniffi.ata_ffi.FfiStatusBalasanPerintah
import uniffi.ata_ffi.FfiUiException
import uniffi.ata_ffi.FfiStatusPerangkat

/** Status balasan `POST /v1/commands` sesuai teknis bagian 2.4 dan `ata-server/src/handler.rs`. */
enum class StatusBalasanPerintah {
    ACCEPTED,
    DUPLICATE,
    GAP,
    HASH_MISMATCH,
    QUARANTINED,
    DEVICE_REJECTED,
    UNSUPPORTED_VERSION,
}

/** Status perangkat dari `GET /v1/devices/status`. */
enum class StatusPerangkat {
    ACTIVE,
    DRAINING,
    REVOKED,
    LOST,
}

/** Muatan biner mentah untuk `POST /v1/commands` (akan diserialisasi sebagai hex JSON). */
class PermintaanKirimPerintah(
    val header: ByteArray,
    val body: ByteArray,
    val prevHash: ByteArray,
    val hash: ByteArray,
)

/** Balasan terverifikasi dari `POST /v1/commands`. */
data class BalasanKirimPerintah(
    val status: StatusBalasanPerintah,
    val lastSeq: ULong,
    val durableSeq: ULong,
    val detail: String?,
)

/** Balasan baca-saja dari `GET /v1/devices/status`. */
data class BalasanStatusPerangkat(
    val deviceId: String,
    val status: StatusPerangkat,
    val lastSeq: ULong,
    val durableSeq: ULong,
)

/** Kesalahan jaringan/protokol untuk pemanggilan arah naik. */
sealed class ErrorKirimJaringan(
    message: String,
    cause: Throwable? = null,
) : RuntimeException(message, cause) {
    class Timeout(message: String, cause: Throwable? = null) : ErrorKirimJaringan(message, cause)
    class ServerSementara(message: String, val httpCode: Int) : ErrorKirimJaringan(message)
    class Jaringan(message: String, cause: Throwable? = null) : ErrorKirimJaringan(message, cause)
    class PermintaanDitolak(message: String, val kodeError: String) : ErrorKirimJaringan(message)
    class BalasanRusak(message: String, cause: Throwable? = null) : ErrorKirimJaringan(message, cause)
}

/** Balasan terverifikasi dari `POST /v1/devices/enroll` (`201 Created`). */
data class BalasanDaftarPerangkat(
    val deviceId: String,
    val storeId: String,
    val storeCode: String,
    val deviceCode: String,
    val status: StatusPerangkat,
    val verifyKeyEd25519: ByteArray? = null,
)

/** Kesalahan pendaftaran perangkat (`ADR-0029` & `RFC-0015`). */
sealed class ErrorDaftar(
    message: String,
    cause: Throwable? = null,
) : RuntimeException(message, cause) {
    /** Pasti belum terkirim ke server (gagal DNS, koneksi ditolak, TLS handshake gagal). */
    class PastiBelumTerkirim(message: String, cause: Throwable? = null) : ErrorDaftar(message, cause)

    /** Tidak pasti apakah server sudah mengonsumsi kode (timeout, putus saat kirim/baca, IOException lain). */
    class TidakPasti(message: String, cause: Throwable? = null) : ErrorDaftar(message, cause)

    class ServerSementara(message: String, val httpCode: Int) : ErrorDaftar(message)
    class BalasanRusak(message: String, cause: Throwable? = null) : ErrorDaftar(message, cause)
    class PermintaanTidakValid(message: String) : ErrorDaftar(message)
    class BuktiTidakValid(message: String) : ErrorDaftar(message)
    class KodeTidakDitemukan(message: String) : ErrorDaftar(message)
    class KodeSudahDipakai(message: String) : ErrorDaftar(message)
    class KonflikPerangkat(message: String) : ErrorDaftar(message)
    class KodeKedaluwarsa(message: String) : ErrorDaftar(message)
    class KodeDicabut(message: String) : ErrorDaftar(message)
}

/**
 * Klien HTTP(S) dasar Android memakai `HttpsURLConnection` bawaan platform (tanpa library jaringan baru).
 *
 * - Mematuhi timeout wajib `ADR-0023` (`5_000 ms` sambung, `10_000 ms` baca).
 * - Mengimplementasikan `FfiPengunduhSinkron` (`GET /v1/sync/downlink`).
 * - Menyediakan `tanyaStatus` dan `kirimPerintah` siap pakai untuk disambungkan di `4.2b.4`
 *   begitu `FfiPengirimSinkron` diekspor oleh `ata-ffi`.
 */
class KlienSinkronHttps internal constructor(
    baseUrl: String,
    private val timeoutSambungMs: Int,
    private val timeoutBacaMs: Int,
    private val pembuatKoneksi: (URL) -> HttpURLConnection,
) : FfiPengunduhSinkron {

    constructor(
        baseUrl: String,
        timeoutSambungMs: Int = TIMEOUT_SAMBUNG_MS,
        timeoutBacaMs: Int = TIMEOUT_BACA_MS,
    ) : this(
        baseUrl = baseUrl,
        timeoutSambungMs = timeoutSambungMs,
        timeoutBacaMs = timeoutBacaMs,
        pembuatKoneksi = ::bukaKoneksiHttps,
    )

    private val baseUrlBersih: String

    init {
        require(timeoutSambungMs > 0) { "timeoutSambungMs wajib > 0" }
        require(timeoutBacaMs > 0) { "timeoutBacaMs wajib > 0" }
        baseUrlBersih = validasiBaseUrlHttps(baseUrl)
    }

    /**
     * Mengambil *trust anchor* Ed25519 (32 byte) lewat TLS tervalidasi (`GET /v1/devices/trust-anchor`).
     *
     * - `503` dengan `"error": "TRUST_ANCHOR_NOT_CONFIGURED"` -> mengembalikan `null` (`Ok(None)`).
     * - `200 OK` dengan `tenant_id` berbeda atau hex tidak valid -> melempar `Sementara`.
     * - Gangguan jaringan, TLS, redirect, atau status lain -> melempar `Sementara`.
     */
    override fun ambilTrustAnchor(
        tenantId: ByteArray,
        deviceId: ByteArray,
    ): ByteArray? {
        val tenantUuid = formatUuidDariBytes(tenantId)
            ?: throw FfiErrorUnduhJaringan.Sementara("tenant_id wajib 16 byte")
        val deviceUuid = formatUuidDariBytes(deviceId)
            ?: throw FfiErrorUnduhJaringan.Sementara("device_id wajib 16 byte")

        val url = URL("$baseUrlBersih/v1/devices/trust-anchor?tenant_id=$tenantUuid&device_id=$deviceUuid")
        var conn: HttpURLConnection? = null
        try {
            val koneksi = siapkanKoneksi(url, "GET")
            conn = koneksi
            val statusCode = koneksi.responseCode
            if (statusCode == HttpURLConnection.HTTP_OK) {
                val obj = try {
                    parseObjekJson(bacaTeksTerbatas(koneksi.inputStream, BATAS_MAKS_BYTE_JSON))
                } catch (e: ErrorKirimJaringan.BalasanRusak) {
                    throw FfiErrorUnduhJaringan.Sementara(e.message ?: "balasan trust-anchor rusak")
                }
                val tenantBalasan = obj.optString("tenant_id", "").trim().lowercase()
                if (tenantBalasan != tenantUuid.lowercase()) {
                    throw FfiErrorUnduhJaringan.Sementara("tenant_id balasan trust-anchor tidak cocok")
                }
                val hexKey = obj.optString("verify_key_ed25519_hex", "").trim()
                return parseHex32Bytes(hexKey)
                    ?: throw FfiErrorUnduhJaringan.Sementara("verify_key_ed25519_hex pada balasan tidak valid")
            }
            if (statusCode == HttpURLConnection.HTTP_UNAVAILABLE) {
                val objErr = bacaJsonAman(koneksi.errorStream)
                val errCode = objErr?.optString("error", "")?.trim().orEmpty()
                if (errCode == "TRUST_ANCHOR_NOT_CONFIGURED") {
                    return null
                }
                throw FfiErrorUnduhJaringan.Sementara("server trust-anchor membalas HTTP 503: $errCode")
            }
            throw FfiErrorUnduhJaringan.Sementara("server trust-anchor membalas HTTP $statusCode")
        } catch (e: FfiErrorUnduhJaringan) {
            throw e
        } catch (e: Exception) {
            throw FfiErrorUnduhJaringan.Sementara("gagal mengambil trust-anchor: ${e.message ?: e.javaClass.simpleName}")
        } finally {
            conn?.disconnect()
        }
    }

    override fun unduhHalaman(
        tenantId: ByteArray,
        storeId: ByteArray,
        cursor: Long,
        limit: UInt,
        epoch: ByteArray?,
        cursorToken: ByteArray?,
    ): ByteArray {
        val tenantUuid = formatUuidDariBytes(tenantId)
            ?: throw FfiErrorUnduhJaringan.Sementara("tenant_id wajib 16 byte")
        val storeUuid = formatUuidDariBytes(storeId)
            ?: throw FfiErrorUnduhJaringan.Sementara("store_id wajib 16 byte")
        if (cursor < 0L) {
            throw FfiErrorUnduhJaringan.Sementara("cursor tidak boleh negatif")
        }
        if (limit == 0u || limit > BATAS_MAKS_LIMIT_DOWNLINK) {
            throw FfiErrorUnduhJaringan.Sementara("limit wajib 1..=1000")
        }
        val epochUuid = if (epoch != null) {
            if (epoch.all { it == 0.toByte() }) {
                throw FfiErrorUnduhJaringan.Sementara("epoch tidak boleh UUID nol")
            }
            formatUuidDariBytes(epoch)
                ?: throw FfiErrorUnduhJaringan.Sementara("epoch wajib 16 byte")
        } else {
            null
        }
        val tokenUuid = if (cursorToken != null) {
            if (cursorToken.all { it == 0.toByte() }) {
                throw FfiErrorUnduhJaringan.Sementara("cursor_token tidak boleh UUID nol")
            }
            formatUuidDariBytes(cursorToken)
                ?: throw FfiErrorUnduhJaringan.Sementara("cursor_token wajib 16 byte")
        } else {
            null
        }

        val sb = StringBuilder("$baseUrlBersih/v1/sync/downlink?tenant_id=$tenantUuid&store_id=$storeUuid&cursor=$cursor&limit=$limit&max_entity_tag=19")
        if (epochUuid != null) {
            sb.append("&epoch=").append(epochUuid)
        }
        if (tokenUuid != null) {
            sb.append("&cursor_token=").append(tokenUuid)
        }
        val url = URL(sb.toString())
        var conn: HttpURLConnection? = null
        try {
            val koneksi = siapkanKoneksi(url, "GET")
            conn = koneksi
            val statusCode = koneksi.responseCode
            if (statusCode == HttpURLConnection.HTTP_CONFLICT) {
                val obj = bacaJsonAman(koneksi.errorStream)
                val code = obj?.optString("code", "")?.trim().orEmpty()
                val detail = obj?.optString("detail", "")?.trim()
                    ?.takeIf { it.isNotEmpty() } ?: code
                when (code) {
                    "RESYNC_REQUIRED" -> {
                        val serverEpochStr = obj?.optString("server_epoch", "")?.trim().orEmpty()
                        val serverEpochBytes = parseUuidKeBytes(serverEpochStr)
                        if (serverEpochBytes == null || serverEpochBytes.all { it == 0.toByte() }) {
                            throw FfiErrorUnduhJaringan.Sementara("server_epoch pada 409 RESYNC_REQUIRED tidak valid")
                        }
                        throw FfiErrorUnduhJaringan.ResyncRequired(serverEpochBytes, detail)
                    }
                    "UPDATE_REQUIRED" -> {
                        throw FfiErrorUnduhJaringan.UpdateRequired(detail)
                    }
                    else -> {
                        throw FfiErrorUnduhJaringan.Sementara("server unduh membalas HTTP 409")
                    }
                }
            }
            if (statusCode != HttpURLConnection.HTTP_OK) {
                throw FfiErrorUnduhJaringan.Sementara("server unduh membalas HTTP $statusCode")
            }
            val contentLength = koneksi.contentLengthLong
            if (contentLength > BATAS_MAKS_BYTE_DOWNLINK.toLong()) {
                throw FfiErrorUnduhJaringan.Sementara("ukuran paket unduh melebihi batas")
            }
            val stream = koneksi.inputStream
                ?: throw FfiErrorUnduhJaringan.Sementara("balasan unduh kosong")
            return stream.use { bacaDenganBatas(it, BATAS_MAKS_BYTE_DOWNLINK) }
        } catch (e: FfiErrorUnduhJaringan) {
            throw e
        } catch (e: SocketTimeoutException) {
            throw FfiErrorUnduhJaringan.Sementara("timeout unduh: ${e.message ?: "habis waktu"}")
        } catch (e: BatasUkuranTerlampaui) {
            throw FfiErrorUnduhJaringan.Sementara("ukuran paket unduh melebihi batas")
        } catch (e: IOException) {
            throw FfiErrorUnduhJaringan.Sementara("gangguan jaringan unduh")
        } finally {
            conn?.disconnect()
        }
    }

    /** Memanggil `GET /v1/devices/status` untuk membaca `status`, `last_seq`, dan `durable_seq`. */
    fun tanyaStatus(
        tenantId: ByteArray,
        deviceId: ByteArray,
    ): BalasanStatusPerangkat {
        val tenantUuid = formatUuidDariBytes(tenantId)
            ?: throw ErrorKirimJaringan.PermintaanDitolak("tenant_id wajib 16 byte", "INVALID_TENANT_ID")
        val deviceUuid = formatUuidDariBytes(deviceId)
            ?: throw ErrorKirimJaringan.PermintaanDitolak("device_id wajib 16 byte", "INVALID_DEVICE_ID")

        val url = URL("$baseUrlBersih/v1/devices/status?tenant_id=$tenantUuid&device_id=$deviceUuid")
        var conn: HttpURLConnection? = null
        try {
            val koneksi = siapkanKoneksi(url, "GET")
            conn = koneksi
            val code = koneksi.responseCode
            if (code in 300..399) {
                throw ErrorKirimJaringan.Jaringan("redirect HTTP $code ditolak")
            }
            if (code == 429 || code in 500..599) {
                throw ErrorKirimJaringan.ServerSementara("server status membalas HTTP $code", code)
            }
            if (code == HttpURLConnection.HTTP_BAD_REQUEST || code == HttpURLConnection.HTTP_NOT_FOUND) {
                val objError = bacaJsonAman(koneksi.errorStream)
                val kodeError = objError?.optString("error", "")?.takeIf { it.isNotBlank() }
                    ?: "HTTP_$code"
                throw ErrorKirimJaringan.PermintaanDitolak("permintaan status ditolak (HTTP $code)", kodeError)
            }
            if (code != HttpURLConnection.HTTP_OK) {
                throw ErrorKirimJaringan.BalasanRusak("kode HTTP status tidak dikenali: $code")
            }

            val obj = parseObjekJson(bacaTeksTerbatas(koneksi.inputStream, BATAS_MAKS_BYTE_JSON))
            val devId = bacaStringWajib(obj, "device_id")
            val statusStr = bacaStringWajib(obj, "status")
            val status = when (statusStr) {
                "active" -> StatusPerangkat.ACTIVE
                "draining" -> StatusPerangkat.DRAINING
                "revoked" -> StatusPerangkat.REVOKED
                "lost" -> StatusPerangkat.LOST
                else -> throw ErrorKirimJaringan.BalasanRusak("status perangkat tidak dikenali")
            }
            val lastSeq = bacaULongWajib(obj, "last_seq")
            val durableSeq = bacaULongWajib(obj, "durable_seq")
            return BalasanStatusPerangkat(
                deviceId = devId,
                status = status,
                lastSeq = lastSeq,
                durableSeq = durableSeq,
            )
        } catch (e: ErrorKirimJaringan) {
            throw e
        } catch (e: SocketTimeoutException) {
            throw ErrorKirimJaringan.Timeout("timeout tanya status", e)
        } catch (e: BatasUkuranTerlampaui) {
            throw ErrorKirimJaringan.BalasanRusak("balasan status melebihi batas ukuran", e)
        } catch (e: IOException) {
            throw ErrorKirimJaringan.Jaringan("gangguan jaringan tanya status", e)
        } finally {
            conn?.disconnect()
        }
    }

    /** Memanggil `POST /v1/commands` dengan isi hex JSON dan memvalidasi kecocokan kode HTTP vs status. */
    fun kirimPerintah(request: PermintaanKirimPerintah): BalasanKirimPerintah {
        val payloadJson = JSONObject()
            .put("header", keHexKecil(request.header))
            .put("body", keHexKecil(request.body))
            .put("prev_hash", keHexKecil(request.prevHash))
            .put("hash", keHexKecil(request.hash))
            .toString()
            .toByteArray(StandardCharsets.UTF_8)

        val url = URL("$baseUrlBersih/v1/commands")
        var conn: HttpURLConnection? = null
        try {
            val koneksi = siapkanKoneksi(url, "POST")
            conn = koneksi
            koneksi.doOutput = true
            koneksi.setRequestProperty("Content-Type", "application/json; charset=utf-8")
            koneksi.setFixedLengthStreamingMode(payloadJson.size)

            koneksi.outputStream.use { it.write(payloadJson) }

            val code = koneksi.responseCode
            if (code in 300..399) {
                throw ErrorKirimJaringan.Jaringan("redirect HTTP $code ditolak")
            }
            if (code == 429 || code in 500..599) {
                throw ErrorKirimJaringan.ServerSementara("server perintah membalas HTTP $code", code)
            }

            val stream = when (code) {
                HttpURLConnection.HTTP_OK -> koneksi.inputStream
                HttpURLConnection.HTTP_CONFLICT,
                HTTP_UNPROCESSABLE_ENTITY,
                HttpURLConnection.HTTP_FORBIDDEN,
                HttpURLConnection.HTTP_BAD_REQUEST,
                -> koneksi.errorStream
                else -> throw ErrorKirimJaringan.BalasanRusak("kode HTTP perintah tidak dikenali: $code")
            }

            val obj = parseObjekJson(bacaTeksTerbatas(stream, BATAS_MAKS_BYTE_JSON))

            // Pada HTTP 400, respons dengan field "error" (tanpa "status") bukan balasan perintah.
            if (code == HttpURLConnection.HTTP_BAD_REQUEST && obj.has("error") && !obj.has("status")) {
                val kodeError = obj.optString("error", "").takeIf { it.isNotBlank() }
                    ?: "INVALID_REQUEST"
                val detail = obj.optString("detail", "")
                val pesan = if (detail.isNotBlank()) "$kodeError: $detail" else kodeError
                throw ErrorKirimJaringan.PermintaanDitolak(pesan, kodeError)
            }

            val status = parseStatusBalasan(bacaStringWajib(obj, "status"))
            pastikanStatusCocokDenganHttp(code, status)
            val lastSeq = bacaULongWajib(obj, "last_seq")
            val durableSeq = bacaULongWajib(obj, "durable_seq")
            val detail = bacaStringOpsional(obj, "detail")

            return BalasanKirimPerintah(
                status = status,
                lastSeq = lastSeq,
                durableSeq = durableSeq,
                detail = detail,
            )
        } catch (e: ErrorKirimJaringan) {
            throw e
        } catch (e: SocketTimeoutException) {
            throw ErrorKirimJaringan.Timeout("timeout kirim perintah", e)
        } catch (e: BatasUkuranTerlampaui) {
            throw ErrorKirimJaringan.BalasanRusak("balasan perintah melebihi batas ukuran", e)
        } catch (e: IOException) {
            throw ErrorKirimJaringan.Jaringan("gangguan jaringan kirim perintah", e)
        } finally {
            conn?.disconnect()
        }
    }

    /**
     * Memanggil `POST /v1/devices/enroll` **tanpa retry otomatis**.
     *
     * Fase `connect()` (termasuk DNS dan TLS *handshake*) dipisahkan dalam blok `try` tersendiri
     * sebelum menulis *body* agar kegagalan yang **pasti belum terkirim** (`UnknownHostException`,
     * `ConnectException`, `SSLException` saat *handshake*) dapat dibedakan dari kegagalan yang
     * tidak pasti (timeout atau `IOException` sesudah tersambung).
     */
    fun daftarPerangkat(
        tenantId: String,
        enrollmentCode: String,
        publicKey: ByteArray,
        proofSignature: ByteArray,
    ): BalasanDaftarPerangkat {
        val payloadJson = JSONObject()
            .put("tenant_id", tenantId.trim())
            .put("enrollment_code", enrollmentCode.trim().lowercase())
            .put("public_key", keHexKecil(publicKey))
            .put("proof_signature", keHexKecil(proofSignature))
            .toString()
            .toByteArray(StandardCharsets.UTF_8)

        val url = URL("$baseUrlBersih/v1/devices/enroll")
        var conn: HttpURLConnection? = null
        try {
            val koneksi = siapkanKoneksi(url, "POST")
            conn = koneksi
            koneksi.doOutput = true
            koneksi.setRequestProperty("Content-Type", "application/json; charset=utf-8")
            koneksi.setFixedLengthStreamingMode(payloadJson.size)

            // Fase 1: koneksi dan TLS handshake eksplisit sebelum menulis body.
            try {
                koneksi.connect()
            } catch (e: SocketTimeoutException) {
                throw ErrorDaftar.TidakPasti("timeout saat menyambung pendaftaran", e)
            } catch (e: UnknownHostException) {
                throw ErrorDaftar.PastiBelumTerkirim("gagal DNS sebelum permintaan terkirim", e)
            } catch (e: ConnectException) {
                throw ErrorDaftar.PastiBelumTerkirim("koneksi ditolak sebelum permintaan terkirim", e)
            } catch (e: SSLException) {
                throw ErrorDaftar.PastiBelumTerkirim("TLS handshake gagal sebelum permintaan terkirim", e)
            } catch (e: IOException) {
                throw ErrorDaftar.TidakPasti("gangguan jaringan saat menyambung pendaftaran", e)
            }

            // Fase 2: kirim body dan baca balasan (kegagalan di sini bersifat tidak pasti).
            koneksi.outputStream.use { it.write(payloadJson) }

            val code = koneksi.responseCode
            if (code in 300..399) {
                throw ErrorDaftar.TidakPasti("redirect HTTP $code ditolak")
            }
            if (code == 429 || code in 500..599) {
                throw ErrorDaftar.ServerSementara("server pendaftaran membalas HTTP $code", code)
            }

            if (code == HttpURLConnection.HTTP_CREATED) {
                val obj = try {
                    parseObjekJson(bacaTeksTerbatas(koneksi.inputStream, BATAS_MAKS_BYTE_JSON))
                } catch (e: ErrorKirimJaringan.BalasanRusak) {
                    throw ErrorDaftar.BalasanRusak(e.message ?: "balasan pendaftaran rusak", e)
                }
                return try {
                    val devId = bacaStringWajib(obj, "device_id")
                    val stId = bacaStringWajib(obj, "store_id")
                    val stCode = bacaStringWajib(obj, "store_code")
                    val devCode = bacaStringWajib(obj, "device_code")
                    val status = when (bacaStringWajib(obj, "status")) {
                        "active" -> StatusPerangkat.ACTIVE
                        "draining" -> StatusPerangkat.DRAINING
                        "revoked" -> StatusPerangkat.REVOKED
                        "lost" -> StatusPerangkat.LOST
                        else -> throw ErrorDaftar.BalasanRusak("status perangkat tidak dikenali")
                    }
                    val verifyKeyHex = obj.optString("verify_key_ed25519_hex", "").trim()
                    val verifyKeyBytes = if (verifyKeyHex.isEmpty()) {
                        null
                    } else {
                        parseHex32Bytes(verifyKeyHex)
                            ?: throw ErrorDaftar.BalasanRusak("verify_key_ed25519_hex pada enroll tidak valid")
                    }
                    BalasanDaftarPerangkat(
                        deviceId = devId,
                        storeId = stId,
                        storeCode = stCode,
                        deviceCode = devCode,
                        status = status,
                        verifyKeyEd25519 = verifyKeyBytes,
                    )
                } catch (e: ErrorDaftar.BalasanRusak) {
                    throw e
                } catch (e: ErrorKirimJaringan.BalasanRusak) {
                    throw ErrorDaftar.BalasanRusak(e.message ?: "field balasan pendaftaran tidak lengkap", e)
                }
            }

            val objErr = try {
                parseObjekJson(bacaTeksTerbatas(koneksi.errorStream, BATAS_MAKS_BYTE_JSON))
            } catch (e: ErrorKirimJaringan.BalasanRusak) {
                throw ErrorDaftar.BalasanRusak(e.message ?: "balasan error pendaftaran rusak", e)
            }
            val kodeErr = objErr.optString("error", "").trim()
            return when (code) {
                HttpURLConnection.HTTP_BAD_REQUEST ->
                    throw ErrorDaftar.PermintaanTidakValid(kodeErr.ifBlank { "INVALID_ENROLLMENT_REQUEST" })
                HttpURLConnection.HTTP_FORBIDDEN ->
                    throw ErrorDaftar.BuktiTidakValid(kodeErr.ifBlank { "INVALID_PROOF_SIGNATURE" })
                HttpURLConnection.HTTP_NOT_FOUND ->
                    throw ErrorDaftar.KodeTidakDitemukan(kodeErr.ifBlank { "ENROLLMENT_CODE_NOT_FOUND" })
                HttpURLConnection.HTTP_CONFLICT -> when (kodeErr) {
                    "ENROLLMENT_CODE_ALREADY_USED" -> throw ErrorDaftar.KodeSudahDipakai(kodeErr)
                    "DEVICE_CONFLICT" -> throw ErrorDaftar.KonflikPerangkat(kodeErr)
                    else -> throw ErrorDaftar.BalasanRusak("kode error 409 tidak dikenali")
                }
                HttpURLConnection.HTTP_GONE -> when (kodeErr) {
                    "ENROLLMENT_CODE_REVOKED" -> throw ErrorDaftar.KodeDicabut(kodeErr)
                    "ENROLLMENT_CODE_EXPIRED" -> throw ErrorDaftar.KodeKedaluwarsa(kodeErr)
                    else -> throw ErrorDaftar.BalasanRusak("kode error 410 tidak dikenali")
                }
                else -> throw ErrorDaftar.BalasanRusak("kode HTTP pendaftaran tidak dikenali: $code")
            }
        } catch (e: ErrorDaftar) {
            throw e
        } catch (e: SocketTimeoutException) {
            throw ErrorDaftar.TidakPasti("timeout pendaftaran", e)
        } catch (e: BatasUkuranTerlampaui) {
            throw ErrorDaftar.BalasanRusak("balasan pendaftaran melebihi batas ukuran", e)
        } catch (e: IOException) {
            throw ErrorDaftar.TidakPasti("gangguan jaringan pendaftaran", e)
        } finally {
            conn?.disconnect()
        }
    }

    /** Menghasilkan adapter `FfiPengirimSinkron` untuk dipasang ke `FfiMesinKasir`. */
    fun sebagaiFfiPengirim(): FfiPengirimSinkron = object : FfiPengirimSinkron {
        override fun tanyaStatus(
            tenantId: ByteArray,
            deviceId: ByteArray,
        ): FfiBalasanStatusServer = try {
            val balasan = this@KlienSinkronHttps.tanyaStatus(tenantId, deviceId)
            val devBytes = parseUuidKeBytes(balasan.deviceId)
                ?: throw FfiErrorKirimJaringan.BalasanRusak("device_id balasan bukan UUID valid")
            val statusFfi = when (balasan.status) {
                StatusPerangkat.ACTIVE -> FfiStatusPerangkat.ACTIVE
                StatusPerangkat.DRAINING -> FfiStatusPerangkat.DRAINING
                StatusPerangkat.REVOKED -> FfiStatusPerangkat.REVOKED
                StatusPerangkat.LOST -> FfiStatusPerangkat.LOST
            }
            FfiBalasanStatusServer(
                deviceId = devBytes,
                status = statusFfi,
                lastSeq = balasan.lastSeq,
                durableSeq = balasan.durableSeq,
            )
        } catch (e: FfiErrorKirimJaringan) {
            throw e
        } catch (e: ErrorKirimJaringan) {
            throw petaErrorKirimKeFfi(e)
        } catch (_: Throwable) {
            throw FfiErrorKirimJaringan.Jaringan("kesalahan tak terduga saat tanya status")
        }

        override fun kirimPerintah(
            perintah: FfiPerintahKirim,
        ): FfiBalasanKirim = try {
            val balasan = this@KlienSinkronHttps.kirimPerintah(
                PermintaanKirimPerintah(
                    header = perintah.header,
                    body = perintah.body,
                    prevHash = perintah.prevHash,
                    hash = perintah.hash,
                ),
            )
            val statusFfi = when (balasan.status) {
                StatusBalasanPerintah.ACCEPTED -> FfiStatusBalasanPerintah.ACCEPTED
                StatusBalasanPerintah.DUPLICATE -> FfiStatusBalasanPerintah.DUPLICATE
                StatusBalasanPerintah.GAP -> FfiStatusBalasanPerintah.GAP
                StatusBalasanPerintah.HASH_MISMATCH -> FfiStatusBalasanPerintah.HASH_MISMATCH
                StatusBalasanPerintah.QUARANTINED -> FfiStatusBalasanPerintah.QUARANTINED
                StatusBalasanPerintah.DEVICE_REJECTED -> FfiStatusBalasanPerintah.DEVICE_REJECTED
                StatusBalasanPerintah.UNSUPPORTED_VERSION -> FfiStatusBalasanPerintah.UNSUPPORTED_VERSION
            }
            FfiBalasanKirim(
                status = statusFfi,
                lastSeq = balasan.lastSeq,
                durableSeq = balasan.durableSeq,
                detail = balasan.detail,
            )
        } catch (e: FfiErrorKirimJaringan) {
            throw e
        } catch (e: ErrorKirimJaringan) {
            throw petaErrorKirimKeFfi(e)
        } catch (_: Throwable) {
            throw FfiErrorKirimJaringan.Jaringan("kesalahan tak terduga saat kirim perintah")
        }
    }

    private fun petaErrorKirimKeFfi(e: ErrorKirimJaringan): FfiErrorKirimJaringan = when (e) {
        is ErrorKirimJaringan.Timeout -> FfiErrorKirimJaringan.Timeout(e.message ?: "timeout")
        is ErrorKirimJaringan.ServerSementara ->
            FfiErrorKirimJaringan.ServerSementara(e.message ?: "server sementara tidak tersedia")
        is ErrorKirimJaringan.BalasanRusak ->
            FfiErrorKirimJaringan.BalasanRusak(e.message ?: "balasan server rusak")
        is ErrorKirimJaringan.PermintaanDitolak ->
            FfiErrorKirimJaringan.BalasanRusak(e.message ?: "permintaan ditolak")
        is ErrorKirimJaringan.Jaringan ->
            FfiErrorKirimJaringan.Jaringan(e.message ?: "gangguan jaringan")
    }

    private fun siapkanKoneksi(url: URL, method: String): HttpURLConnection {
        val conn = pembuatKoneksi(url)
        conn.requestMethod = method
        conn.connectTimeout = timeoutSambungMs
        conn.readTimeout = timeoutBacaMs
        conn.instanceFollowRedirects = false
        conn.useCaches = false
        return conn
    }

    private fun pastikanStatusCocokDenganHttp(code: Int, status: StatusBalasanPerintah) {
        val cocok = when (code) {
            HttpURLConnection.HTTP_OK ->
                status == StatusBalasanPerintah.ACCEPTED || status == StatusBalasanPerintah.DUPLICATE
            HttpURLConnection.HTTP_CONFLICT ->
                status == StatusBalasanPerintah.GAP
            HTTP_UNPROCESSABLE_ENTITY ->
                status == StatusBalasanPerintah.HASH_MISMATCH || status == StatusBalasanPerintah.QUARANTINED
            HttpURLConnection.HTTP_FORBIDDEN ->
                status == StatusBalasanPerintah.DEVICE_REJECTED
            HttpURLConnection.HTTP_BAD_REQUEST ->
                status == StatusBalasanPerintah.UNSUPPORTED_VERSION
            else -> false
        }
        if (!cocok) {
            throw ErrorKirimJaringan.BalasanRusak(
                "status balasan ${status.name} tidak cocok dengan HTTP $code",
            )
        }
    }

    private fun parseStatusBalasan(nilai: String): StatusBalasanPerintah = when (nilai) {
        "ACCEPTED" -> StatusBalasanPerintah.ACCEPTED
        "DUPLICATE" -> StatusBalasanPerintah.DUPLICATE
        "GAP" -> StatusBalasanPerintah.GAP
        "HASH_MISMATCH" -> StatusBalasanPerintah.HASH_MISMATCH
        "QUARANTINED" -> StatusBalasanPerintah.QUARANTINED
        "DEVICE_REJECTED" -> StatusBalasanPerintah.DEVICE_REJECTED
        "UNSUPPORTED_VERSION" -> StatusBalasanPerintah.UNSUPPORTED_VERSION
        else -> throw ErrorKirimJaringan.BalasanRusak("status balasan tidak dikenali")
    }

    private fun bacaJsonAman(stream: InputStream?): JSONObject? {
        if (stream == null) return null
        return try {
            parseObjekJson(bacaTeksTerbatas(stream, BATAS_MAKS_BYTE_JSON))
        } catch (_: RuntimeException) {
            null
        } catch (_: IOException) {
            null
        }
    }

    private fun bacaTeksTerbatas(stream: InputStream?, batasByte: Int): String {
        if (stream == null) {
            throw ErrorKirimJaringan.BalasanRusak("isi balasan kosong")
        }
        val bytes = stream.use { bacaDenganBatas(it, batasByte) }
        return String(bytes, StandardCharsets.UTF_8)
    }

    private fun parseObjekJson(teks: String): JSONObject {
        val bersih = teks.trim()
        if (!bersih.startsWith("{") || !bersih.endsWith("}")) {
            throw ErrorKirimJaringan.BalasanRusak("balasan bukan objek JSON valid")
        }
        return try {
            JSONObject(bersih)
        } catch (e: JSONException) {
            throw ErrorKirimJaringan.BalasanRusak("format JSON balasan rusak", e)
        }
    }

    private fun bacaStringWajib(obj: JSONObject, nama: String): String {
        if (!obj.has(nama) || obj.isNull(nama)) {
            throw ErrorKirimJaringan.BalasanRusak("field '$nama' hilang atau null")
        }
        val nilai = obj.opt(nama)
        if (nilai !is String || nilai.isBlank()) {
            throw ErrorKirimJaringan.BalasanRusak("field '$nama' wajib string tidak kosong")
        }
        return nilai
    }

    private fun bacaStringOpsional(obj: JSONObject, nama: String): String? {
        if (!obj.has(nama) || obj.isNull(nama)) return null
        val nilai = obj.opt(nama)
        if (nilai !is String) {
            throw ErrorKirimJaringan.BalasanRusak("field '$nama' wajib string atau null")
        }
        return nilai.takeIf { it.isNotEmpty() }
    }

    private fun bacaULongWajib(obj: JSONObject, nama: String): ULong {
        if (!obj.has(nama) || obj.isNull(nama)) {
            throw ErrorKirimJaringan.BalasanRusak("field '$nama' hilang atau null")
        }
        val mentah = obj.opt(nama)
        val bigInt = when (mentah) {
            is Int -> BigInteger.valueOf(mentah.toLong())
            is Long -> BigInteger.valueOf(mentah)
            is BigInteger -> mentah
            else -> throw ErrorKirimJaringan.BalasanRusak("field '$nama' wajib bilangan bulat")
        }
        if (bigInt.signum() < 0 || bigInt > BATAS_MAKS_ULONG) {
            throw ErrorKirimJaringan.BalasanRusak("field '$nama' di luar rentang uint64")
        }
        return bigInt.toLong().toULong()
    }

    private class BatasUkuranTerlampaui : IOException("balasan melebihi batas ukuran")

    companion object {
        const val TIMEOUT_SAMBUNG_MS: Int = 5_000
        const val TIMEOUT_BACA_MS: Int = 10_000
        const val BATAS_MAKS_BYTE_DOWNLINK: Int = 1_048_576 + 1_024
        const val BATAS_MAKS_BYTE_JSON: Int = 65_536
        val BATAS_MAKS_LIMIT_DOWNLINK: UInt = 1_000u

        private const val HTTP_UNPROCESSABLE_ENTITY: Int = 422
        private const val UKURAN_BUFFER_BACA: Int = 8_192
        private val BATAS_MAKS_ULONG: BigInteger = BigInteger("18446744073709551615")

        private fun bukaKoneksiHttps(url: URL): HttpURLConnection {
            val koneksi = url.openConnection()
            if (koneksi !is HttpsURLConnection) {
                throw IOException("koneksi wajib menggunakan HTTPS")
            }
            return koneksi
        }

        internal fun validasiBaseUrlHttps(raw: String): String = try {
            uniffi.ata_ffi.validasiBaseUrlHttpsFfi(raw)
        } catch (e: FfiUiException.Kode) {
            throw IllegalArgumentException(e.detail ?: "format baseUrl tidak valid")
        }

        internal fun bacaDenganBatas(stream: InputStream, batasByte: Int): ByteArray {
            val out = ByteArrayOutputStream(minOf(batasByte, UKURAN_BUFFER_BACA))
            val buf = ByteArray(UKURAN_BUFFER_BACA)
            var total = 0
            while (true) {
                val sisa = (batasByte + 1) - total
                val jumlah = stream.read(buf, 0, minOf(buf.size, sisa))
                if (jumlah < 0) break
                total += jumlah
                if (total > batasByte) {
                    throw BatasUkuranTerlampaui()
                }
                out.write(buf, 0, jumlah)
            }
            return out.toByteArray()
        }

        internal fun formatUuidDariBytes(bytes: ByteArray): String? =
            uniffi.ata_ffi.formatUuidDariBytesFfi(bytes)

        internal fun parseUuidKeBytes(raw: String): ByteArray? =
            uniffi.ata_ffi.parseUuidKeBytesFfi(raw)

        internal fun keHexKecil(bytes: ByteArray): String =
            uniffi.ata_ffi.keHexKecilFfi(bytes)

        internal fun parseHex32Bytes(raw: String): ByteArray? =
            uniffi.ata_ffi.parseHex32BytesFfi(raw)
    }
}
