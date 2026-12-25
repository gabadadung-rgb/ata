package id.ata.kasir

import uniffi.ata_ffi.FfiMesinKasir

/**
 * Pengisi data contoh khusus build `debug`.
 *
 * File ini tidak ikut dikompilasi pada build `release`.
 */
object DataContohDev {
    fun isiJikaPerlu(mesin: FfiMesinKasir) {
        mesin.isiDataContohDev()
    }
}
