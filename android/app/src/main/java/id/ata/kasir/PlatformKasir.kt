package id.ata.kasir

import uniffi.ata_ffi.FfiPembuatId
import uniffi.ata_ffi.FfiSumberJam

/**
 * Adaptor jam Android ke kontrak UniFFI `ata-ffi`.
 */
class SumberJamAndroid : FfiSumberJam {
    override fun sekarangMs(): Long = System.currentTimeMillis()

    override fun tanggalBisnis(): UInt = uniffi.ata_ffi.tanggalBisnisWibFfi(sekarangMs())
}

/**
 * Adaptor pembuat ID UUIDv7 ke kontrak UniFFI `ata-ffi`.
 */
class PembuatIdAndroid(
    private val pembuat: () -> ByteArray = {
        uniffi.ata_ffi.buatUuidV7BaruFfi(System.currentTimeMillis())
    },
) : FfiPembuatId {
    override fun idBaru(): ByteArray = pembuat()
}
