package id.ata.kasir

import java.util.concurrent.atomic.AtomicBoolean
import uniffi.ata_ffi.FfiIdentitasPerangkatBaru
import uniffi.ata_ffi.FfiKeputusanAwalPendaftaran
import uniffi.ata_ffi.FfiRencanaSaatDibuka
import uniffi.ata_ffi.FfiStatusDaftar

/** Hasil pembuatan bukti kepemilikan kunci Ed25519 dari `ata-ffi`. */
data class BuktiDaftarEd25519(
    val publicKey: ByteArray,
    val proofSignature: ByteArray,
)

/** Kontrak penyimpanan seed Ed25519 (terbungkus Android Keystore pada implementasi asli). */
interface PenyimpanSeedEd25519 {
    fun buatDanSimpanSeedBaru(): ByteArray
    fun bacaSeed(): ByteArray?
}

/** Kontrak pembuatan bukti pendaftaran (`buat_bukti_daftar_ed25519` dari `ata-ffi`). */
interface PembuatBuktiDaftar {
    fun buatBukti(
        seed: ByteArray,
        tenantId: ByteArray,
        enrollmentCode: String,
    ): BuktiDaftarEd25519
}

/** Kontrak klien HTTP pendaftaran (`POST /v1/devices/enroll`). */
interface KlienDaftarPerangkat {
    fun daftarPerangkat(
        serverUrl: String,
        tenantId: String,
        enrollmentCode: String,
        publicKey: ByteArray,
        proofSignature: ByteArray,
    ): BalasanDaftarPerangkat
}

/** Kontrak penyimpanan identitas ke `ata_toko.db` melalui `ata-core`/`ata-ffi`. */
interface PenyimpanIdentitasDb {
    fun simpanIdentitasPerangkat(identitas: FfiIdentitasPerangkatBaru)
    fun simpanIdentitasPerangkat(
        identitas: FfiIdentitasPerangkatBaru,
        verifyKeyEd25519: ByteArray?,
    ) {
        simpanIdentitasPerangkat(identitas)
    }
    /** Mengembalikan pasangan `(deviceRegistered, initialSyncDone)`. */
    fun statusPerangkat(): Pair<Boolean, Boolean>
}

/** Kontrak pemasangan `KlienSinkronHttps` ke `MesinKasir` sesudah pendaftaran/startup. */
interface PemasangKlienSinkron {
    fun pasang(serverUrl: String)
}

/** Keputusan alur awal saat aplikasi dibuka berdasarkan status tersimpan dan isi `ata_toko.db`. */
enum class KeputusanAwalPendaftaran {
    TAMPILKAN_DAFTAR,
    PULIHKAN_MINTA_KODE_BARU,
    SIAPKAN_DATA_TOKO,
    SIAP_MASUK,
    SIAP_MASUK_SINKRON_BERHENTI,
    ERROR_STATUS_ATAU_URL_HILANG,
    ;

    companion object {
        internal fun dariFfi(k: FfiKeputusanAwalPendaftaran): KeputusanAwalPendaftaran = when (k) {
            FfiKeputusanAwalPendaftaran.TAMPILKAN_DAFTAR -> TAMPILKAN_DAFTAR
            FfiKeputusanAwalPendaftaran.PULIHKAN_MINTA_KODE_BARU -> PULIHKAN_MINTA_KODE_BARU
            FfiKeputusanAwalPendaftaran.SIAPKAN_DATA_TOKO -> SIAPKAN_DATA_TOKO
            FfiKeputusanAwalPendaftaran.SIAP_MASUK -> SIAP_MASUK
            FfiKeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI -> SIAP_MASUK_SINKRON_BERHENTI
            FfiKeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG -> ERROR_STATUS_ATAU_URL_HILANG
        }
    }
}

/** Hasil memulihkan alamat server saat perangkat sudah terdaftar dan `initialSyncDone == false`. */
sealed interface HasilPulihkanUrlServer {
    data class Berhasil(val serverUrl: String) : HasilPulihkanUrlServer
    data class Gagal(val pesanAman: String) : HasilPulihkanUrlServer
}

/** Hasil menjalankan alur pendaftaran satu kali. */
sealed interface HasilDaftarPerangkat {
    data class Berhasil(val balasan: BalasanDaftarPerangkat) : HasilDaftarPerangkat
    data class BerhasilDenganPeringatan(
        val balasan: BalasanDaftarPerangkat,
        val statusTersimpan: Boolean,
        val klienTerpasang: Boolean,
        val pesanAman: String,
    ) : HasilDaftarPerangkat
    data class GagalSudahTerdaftar(val pesanAman: String) : HasilDaftarPerangkat
    data class GagalSedangBerjalan(val pesanAman: String) : HasilDaftarPerangkat
    data class GagalBolehUlangQr(val pesanAman: String) : HasilDaftarPerangkat
    data class GagalMintaKodeBaru(val pesanAman: String) : HasilDaftarPerangkat
}

/**
 * Pengatur alur pendaftaran perangkat tahan mati mendadak (`ADR-0029`, PR-3 `4.2b.5c`).
 *
 * Seluruh dependensi (Keystore, FFI, DB, klien HTTP, dan pemasang sinkron) disuntik lewat
 * interface sehingga dapat diuji penuh di unit test JVM tanpa perangkat Android.
 *
 * Urutan wajib saat mendaftar:
 * 1. Tulis `seed` Ed25519 dan status `"mendaftar"` secara atomik (tahan mati mendadak).
 * 2. Buat bukti tanda tangan via `ata-ffi`, lalu selalu nol-kan `seed` di blok `finally`.
 * 3. Kirim `POST /v1/devices/enroll` (tanpa retry otomatis).
 * 4. Jika `201` valid: simpan identitas ke `ata_toko.db`.
 * 5. Ubah status menjadi `"terdaftar"`.
 * 6. Pasang `KlienSinkronHttps(serverUrl)`.
 */
class PengaturDaftarPerangkat(
    private val penyimpanSeed: PenyimpanSeedEd25519,
    private val penyimpanStatus: PenyimpanStatusDaftar,
    private val pembuatBukti: PembuatBuktiDaftar,
    private val klienDaftar: KlienDaftarPerangkat,
    private val penyimpanDb: PenyimpanIdentitasDb,
    private val pemasangKlien: PemasangKlienSinkron,
    private val rencanaSaatDibuka: (
        deviceRegistered: Boolean,
        initialSyncDone: Boolean,
        fileRusak: Boolean,
        serverUrlKosong: Boolean,
        statusDaftar: FfiStatusDaftar,
    ) -> FfiRencanaSaatDibuka = { devReg, syncDone, rusak, urlKosong, status ->
        uniffi.ata_ffi.rencanaSaatDibukaFfi(devReg, syncDone, rusak, urlKosong, status)
    },
    private val pesanPeringatan: (statusTersimpan: Boolean, klienTerpasang: Boolean) -> String = { st, kl ->
        uniffi.ata_ffi.pesanHasilDaftarPeringatanFfi(st, kl)
    },
) {
    private val sedangMendaftar = AtomicBoolean(false)

    /** Mengevaluasi kondisi pemulihan 3 titik saat aplikasi dibuka memakai rencana dari `ata-core`. */
    fun evaluasiSaatDibuka(): KeputusanAwalPendaftaran {
        val status = penyimpanStatus.muat()
        val (deviceRegistered, initialSyncDone) = penyimpanDb.statusPerangkat()
        val url = status.serverUrl
        val rencana = rencanaSaatDibuka(
            deviceRegistered,
            initialSyncDone,
            status.fileRusak,
            url.isNullOrBlank(),
            status.statusDaftar.keFfi(),
        )

        if (!rencana.perluPasangKlien || url.isNullOrBlank()) {
            return KeputusanAwalPendaftaran.dariFfi(rencana.keputusanJikaSukses)
        }
        return try {
            if (rencana.perluSimpanTerdaftar) {
                penyimpanStatus.simpanStatus(
                    statusBaru = StatusDaftar.TERDAFTAR,
                    urlBaru = url,
                    modeBaru = ModeAplikasi.TOKO,
                )
            }
            pemasangKlien.pasang(url)
            KeputusanAwalPendaftaran.dariFfi(rencana.keputusanJikaSukses)
        } catch (_: Throwable) {
            KeputusanAwalPendaftaran.dariFfi(rencana.keputusanJikaGagalEfek)
        }
    }

    /**
     * Memulihkan `server_url` dan memasang ulang klien sinkron HANYA bila perangkat sudah
     * terdaftar (`deviceRegistered == true`) dan unduhan awal belum selesai (`initialSyncDone == false`).
     */
    fun pulihkanUrlServerTerdaftar(urlMentah: String): HasilPulihkanUrlServer {
        val (deviceRegistered, initialSyncDone) = try {
            penyimpanDb.statusPerangkat()
        } catch (_: Throwable) {
            return HasilPulihkanUrlServer.Gagal(
                "Gagal membaca status perangkat lokal. Data toko tetap aman; coba lagi.",
            )
        }
        if (!deviceRegistered) {
            return HasilPulihkanUrlServer.Gagal(
                "HP belum terdaftar. Gunakan kode dari tim Ata.",
            )
        }
        if (initialSyncDone) {
            return HasilPulihkanUrlServer.Gagal(
                "Isi ulang alamat pusat Ata hanya diizinkan sebelum unduhan awal selesai.",
            )
        }
        val urlValid = try {
            KlienSinkronHttps.validasiBaseUrlHttps(urlMentah)
        } catch (_: IllegalArgumentException) {
            return HasilPulihkanUrlServer.Gagal(
                "Alamat pusat Ata belum benar. Pastikan diawali https://.",
            )
        }
        return try {
            penyimpanStatus.simpanStatus(
                statusBaru = StatusDaftar.TERDAFTAR,
                urlBaru = urlValid,
                modeBaru = ModeAplikasi.TOKO,
            )
            pemasangKlien.pasang(urlValid)
            HasilPulihkanUrlServer.Berhasil(urlValid)
        } catch (_: Throwable) {
            HasilPulihkanUrlServer.Gagal(
                "Gagal menyimpan alamat pusat Ata atau menyiapkan koneksi. Data toko tetap aman; periksa penyimpanan lalu coba lagi.",
            )
        }
    }

    /**
     * Mengatur ulang file status pendaftaran rusak ke `BELUM` HANYA bila perangkat belum terdaftar
     * di `ata_toko.db`. Tidak pernah menghapus database maupun seed.
     */
    fun resetStatusRusakBelumTerdaftar(): Boolean {
        val sudahTerdaftar = try {
            penyimpanDb.statusPerangkat().first
        } catch (_: Throwable) {
            return false
        }
        if (sudahTerdaftar) return false
        return try {
            penyimpanStatus.simpanStatus(
                statusBaru = StatusDaftar.BELUM,
                urlBaru = null,
                modeBaru = ModeAplikasi.TOKO,
            )
            true
        } catch (_: Throwable) {
            false
        }
    }

    /** Menjalankan pendaftaran perangkat dengan urutan tahan mati mendadak (`ADR-0029`). */
    fun daftarkan(qr: DataQrDaftar): HasilDaftarPerangkat {
        if (!sedangMendaftar.compareAndSet(false, true)) {
            return HasilDaftarPerangkat.GagalSedangBerjalan(
                "Pendaftaran sedang berjalan. Tunggu hingga selesai.",
            )
        }
        return try {
            daftarkanInternal(qr)
        } finally {
            sedangMendaftar.set(false)
        }
    }

    private fun daftarkanInternal(qr: DataQrDaftar): HasilDaftarPerangkat {
        val sudahTerdaftar = try {
            penyimpanDb.statusPerangkat().first
        } catch (_: Throwable) {
            return HasilDaftarPerangkat.GagalBolehUlangQr(
                "Gagal membaca status HP ini. Anda bisa mencoba lagi dengan kode yang sama.",
            )
        }
        if (sudahTerdaftar) {
            return HasilDaftarPerangkat.GagalSudahTerdaftar(
                "Perangkat ini sudah terdaftar di toko.",
            )
        }

        val seed = try {
            penyimpanSeed.buatDanSimpanSeedBaru()
        } catch (_: Throwable) {
            return HasilDaftarPerangkat.GagalBolehUlangQr(
                "Gagal menyiapkan keamanan HP. Periksa ruang penyimpanan lalu coba lagi dengan kode yang sama.",
            )
        }
        val bukti = try {
            penyimpanStatus.simpanStatus(
                statusBaru = StatusDaftar.MENDAFTAR,
                urlBaru = qr.serverUrl,
                modeBaru = ModeAplikasi.TOKO,
            )
            pembuatBukti.buatBukti(
                seed = seed,
                tenantId = qr.tenantIdBytes,
                enrollmentCode = qr.enrollmentCode,
            )
        } catch (_: Throwable) {
            val kembaliBelum = kembalikanStatusBelumDenganAman(qr.serverUrl)
            return if (kembaliBelum) {
                HasilDaftarPerangkat.GagalBolehUlangQr(
                    "Gagal menyiapkan pendaftaran. Anda bisa mencoba lagi dengan kode yang sama.",
                )
            } else {
                HasilDaftarPerangkat.GagalMintaKodeBaru(
                    "Gagal menyiapkan pendaftaran. Periksa ruang penyimpanan HP, lalu minta kode baru dari tim Ata.",
                )
            }
        } finally {
            // BUG-0045 (sisi Kotlin): selalu nol-kan seed segera sesudah pemanggilan FFI.
            seed.fill(0)
        }

        val balasan = try {
            klienDaftar.daftarPerangkat(
                serverUrl = qr.serverUrl,
                tenantId = qr.tenantId,
                enrollmentCode = qr.enrollmentCode,
                publicKey = bukti.publicKey,
                proofSignature = bukti.proofSignature,
            )
        } catch (e: ErrorDaftar.PastiBelumTerkirim) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Tidak dapat terhubung ke pusat Ata. Kode yang sama masih boleh dicoba lagi.",
                bolehUlangQr = true,
            )
        } catch (e: ErrorDaftar.PermintaanTidakValid) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Pendaftaran ditolak. Periksa kode lalu coba lagi.",
                bolehUlangQr = true,
            )
        } catch (e: ErrorDaftar.BuktiTidakValid) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Pendaftaran belum bisa diverifikasi. Silakan coba lagi.",
                bolehUlangQr = true,
            )
        } catch (_: ErrorDaftar.KodeTidakDitemukan) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Kode tidak ditemukan. Minta kode baru dari tim Ata.",
                bolehUlangQr = false,
            )
        } catch (_: ErrorDaftar.KodeSudahDipakai) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Kode sudah pernah dipakai. Minta kode baru dari tim Ata.",
                bolehUlangQr = false,
            )
        } catch (_: ErrorDaftar.KonflikPerangkat) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Data HP ini bentrok dengan perangkat lain. Minta kode baru dari tim Ata.",
                bolehUlangQr = false,
            )
        } catch (_: ErrorDaftar.KodeKedaluwarsa) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Kode sudah habis masa berlakunya. Minta kode baru dari tim Ata.",
                bolehUlangQr = false,
            )
        } catch (_: ErrorDaftar.KodeDicabut) {
            return hasilGagalKembaliBelum(
                url = qr.serverUrl,
                pesanJikaBelum = "Kode sudah dibatalkan. Minta kode baru dari tim Ata.",
                bolehUlangQr = false,
            )
        } catch (_: ErrorDaftar.TidakPasti) {
            // Tidak pasti apakah server sudah mengonsumsi kode -> status tetap MENDAFTAR.
            return HasilDaftarPerangkat.GagalMintaKodeBaru(
                "Koneksi terputus atau habis waktu. Demi keamanan, minta kode baru dari tim Ata.",
            )
        } catch (_: ErrorDaftar.ServerSementara) {
            // 5xx: server bisa saja sudah commit sebelum gagal membalas -> status tetap MENDAFTAR.
            return HasilDaftarPerangkat.GagalMintaKodeBaru(
                "Pusat Ata sedang bermasalah. Demi keamanan, minta kode baru dari tim Ata.",
            )
        } catch (_: ErrorDaftar.BalasanRusak) {
            // Balasan rusak: status tetap MENDAFTAR.
            return HasilDaftarPerangkat.GagalMintaKodeBaru(
                "Balasan dari pusat Ata tidak dapat dibaca. Demi keamanan, minta kode baru dari tim Ata.",
            )
        }

        val storeBytes = KlienSinkronHttps.parseUuidKeBytes(balasan.storeId)
            ?: return HasilDaftarPerangkat.GagalMintaKodeBaru(
                "Data toko dari pusat Ata tidak valid. Demi keamanan, minta kode baru dari tim Ata.",
            )
        val deviceBytes = KlienSinkronHttps.parseUuidKeBytes(balasan.deviceId)
            ?: return HasilDaftarPerangkat.GagalMintaKodeBaru(
                "Data HP dari pusat Ata tidak valid. Demi keamanan, minta kode baru dari tim Ata.",
            )

        try {
            penyimpanDb.simpanIdentitasPerangkat(
                FfiIdentitasPerangkatBaru(
                    tenantId = qr.tenantIdBytes,
                    storeId = storeBytes,
                    deviceId = deviceBytes,
                    storeCode = balasan.storeCode,
                    deviceCode = balasan.deviceCode,
                ),
                balasan.verifyKeyEd25519,
            )
        } catch (_: Throwable) {
            // 201 sudah diterima tetapi simpan DB gagal -> status tetap MENDAFTAR.
            return HasilDaftarPerangkat.GagalMintaKodeBaru(
                "Gagal menyimpan pendaftaran di HP. Demi keamanan, minta kode baru dari tim Ata.",
            )
        }

        // Sesudah simpan_identitas_perangkat berhasil, perangkat SUDAH terdaftar di ata_toko.db.
        // Kegagalan simpan status atau pasang klien TIDAK boleh meminta kode daftar baru.
        val statusTersimpan = try {
            penyimpanStatus.simpanStatus(
                statusBaru = StatusDaftar.TERDAFTAR,
                urlBaru = qr.serverUrl,
                modeBaru = ModeAplikasi.TOKO,
            )
            true
        } catch (_: Throwable) {
            false
        }

        val klienTerpasang = try {
            pemasangKlien.pasang(qr.serverUrl)
            true
        } catch (_: Throwable) {
            false
        }

        return if (statusTersimpan && klienTerpasang) {
            HasilDaftarPerangkat.Berhasil(balasan)
        } else {
            HasilDaftarPerangkat.BerhasilDenganPeringatan(
                balasan = balasan,
                statusTersimpan = statusTersimpan,
                klienTerpasang = klienTerpasang,
                pesanAman = pesanPeringatan(statusTersimpan, klienTerpasang),
            )
        }
    }

    private fun kembalikanStatusBelumDenganAman(url: String): Boolean = try {
        penyimpanStatus.simpanStatus(StatusDaftar.BELUM, urlBaru = url)
        true
    } catch (_: Throwable) {
        false
    }

    private fun hasilGagalKembaliBelum(
        url: String,
        pesanJikaBelum: String,
        bolehUlangQr: Boolean,
    ): HasilDaftarPerangkat {
        val kembaliBelum = kembalikanStatusBelumDenganAman(url)
        if (!kembaliBelum) {
            return HasilDaftarPerangkat.GagalMintaKodeBaru(
                "Gagal memperbarui status lokal. Periksa penyimpanan HP, lalu minta kode daftar baru dari admin.",
            )
        }
        return if (bolehUlangQr) {
            HasilDaftarPerangkat.GagalBolehUlangQr(pesanJikaBelum)
        } else {
            HasilDaftarPerangkat.GagalMintaKodeBaru(pesanJikaBelum)
        }
    }
}
