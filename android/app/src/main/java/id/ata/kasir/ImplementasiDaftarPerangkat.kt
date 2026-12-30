package id.ata.kasir

import uniffi.ata_ffi.FfiIdentitasPerangkatBaru
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.buatBuktiDaftarEd25519

/**
 * Implementasi asli [PembuatBuktiDaftar] yang memanggil fungsi Rust `buat_bukti_daftar_ed25519`
 * melalui UniFFI (`ata-ffi`).
 */
class PembuatBuktiDaftarFfi : PembuatBuktiDaftar {
    override fun buatBukti(
        seed: ByteArray,
        tenantId: ByteArray,
        enrollmentCode: String,
    ): BuktiDaftarEd25519 {
        val hasil = buatBuktiDaftarEd25519(
            seed = seed,
            tenantId = tenantId,
            enrollmentCode = enrollmentCode,
        )
        return BuktiDaftarEd25519(
            publicKey = hasil.publicKey,
            proofSignature = hasil.proofSignature,
        )
    }
}

/**
 * Implementasi asli [KlienDaftarPerangkat] berbasis [KlienSinkronHttps] (`POST /v1/devices/enroll`).
 */
class KlienDaftarPerangkatHttps(
    private val pembuatKlien: (String) -> KlienSinkronHttps = { url -> KlienSinkronHttps(url) },
) : KlienDaftarPerangkat {
    override fun daftarPerangkat(
        serverUrl: String,
        tenantId: String,
        enrollmentCode: String,
        publicKey: ByteArray,
        proofSignature: ByteArray,
    ): BalasanDaftarPerangkat = pembuatKlien(serverUrl).daftarPerangkat(
        tenantId = tenantId,
        enrollmentCode = enrollmentCode,
        publicKey = publicKey,
        proofSignature = proofSignature,
    )
}

/**
 * Implementasi asli [PenyimpanIdentitasDb] yang membaca/menulis `device_state` pada `ata_toko.db`
 * melalui [FfiMesinKasir].
 */
class PenyimpanIdentitasDbFfi(
    private val mesin: FfiMesinKasir,
) : PenyimpanIdentitasDb {
    override fun simpanIdentitasPerangkat(identitas: FfiIdentitasPerangkatBaru) {
        mesin.simpanIdentitasPerangkatDenganTrustAnchor(identitas, null)
    }

    override fun simpanIdentitasPerangkat(
        identitas: FfiIdentitasPerangkatBaru,
        verifyKeyEd25519: ByteArray?,
    ) {
        mesin.simpanIdentitasPerangkatDenganTrustAnchor(identitas, verifyKeyEd25519)
    }

    override fun statusPerangkat(): Pair<Boolean, Boolean> {
        val sync = mesin.stateSaatIni().sync
        return sync.deviceRegistered to sync.initialSyncDone
    }
}

/**
 * Implementasi asli [PemasangKlienSinkron] yang membangun [KlienSinkronHttps] tervalidasi HTTPS
 * lalu memasangnya ke [KasirViewModel] lewat callback [pasangKlien].
 */
class PemasangKlienSinkronKasir(
    private val pasangKlien: (KlienSinkronHttps) -> Unit,
    private val pembuatKlien: (String) -> KlienSinkronHttps = { url -> KlienSinkronHttps(url) },
) : PemasangKlienSinkron {
    override fun pasang(serverUrl: String) {
        val klien = pembuatKlien(serverUrl)
        pasangKlien(klien)
    }
}
