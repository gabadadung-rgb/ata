package id.ata.kasir

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Kesalahan saat membuka atau membuat kunci database SQLCipher.
 *
 * Pesan kesalahan sengaja ringkas dan tidak pernah memuat isi kunci maupun path sensitif.
 */
class KunciDbError(message: String, cause: Throwable? = null) : Exception(message, cause)

/**
 * Mengelola kunci acak 32 byte untuk SQLCipher yang dibungkus memakai Android Keystore
 * (AES-256-GCM) dan disimpan secara atomik di `context.noBackupFilesDir`.
 *
 * Perilaku fail-closed: jika file database `ata.db` sudah ada tetapi file kunci hilang,
 * rusak, atau gagal didekripsi, class ini akan melempar [KunciDbError] dan tidak pernah
 * membuat kunci baru yang bisa menimpa data toko.
 */
class PenyimpanKunciDb(
    private val noBackupDir: File,
    private val namaFileDb: String = NAMA_FILE_DB,
    private val namaFileKunci: String = NAMA_FILE_KUNCI,
) {
    private val fileDb = File(noBackupDir, namaFileDb)
    private val fileKunci = File(noBackupDir, namaFileKunci)
    private val fileKunciSementara = File(noBackupDir, "$namaFileKunci.tmp")

    val jalurDatabase: String
        get() = fileDb.absolutePath

    /**
     * Membuka kunci 32 byte (atau membuatnya sekali saat instalasi benar-benar baru),
     * lalu langsung menimpanya dengan nol di blok `finally`.
     */
    fun <T> pakaiKunci(aksi: (ByteArray) -> T): T {
        val kunci = ambilAtauBuatKunci()
        try {
            return aksi(kunci)
        } finally {
            kunci.fill(0)
        }
    }

    private fun ambilAtauBuatKunci(): ByteArray {
        val dbSudahAda = fileDb.exists()
        val kunciSudahAda = fileKunci.exists()

        if (!kunciSudahAda) {
            if (dbSudahAda) {
                throw KunciDbError("Kunci database hilang sementara file database sudah ada.")
            }
            val kunciBaru = ByteArray(PANJANG_KUNCI_BYTE)
            try {
                SecureRandom().nextBytes(kunciBaru)
                simpanKunciTerbungkusAtomik(kunciBaru)
                return kunciBaru.copyOf()
            } finally {
                kunciBaru.fill(0)
            }
        }

        return bacaDanBukaKunci()
    }

    private fun simpanKunciTerbungkusAtomik(kunciMentah: ByteArray) {
        try {
            val kunciUtama = ambilAtauBuatKunciUtama()
            val cipher = Cipher.getInstance(TRANSFORMASI_AES_GCM)
            cipher.init(Cipher.ENCRYPT_MODE, kunciUtama)
            val iv = cipher.iv
            if (iv.isEmpty() || iv.size > 255) {
                throw KunciDbError("Panjang IV enkripsi tidak valid.")
            }
            val ciphertext = cipher.doFinal(kunciMentah)

            if (!noBackupDir.exists() && !noBackupDir.mkdirs()) {
                throw KunciDbError("Gagal menyiapkan folder penyimpanan kunci.")
            }

            FileOutputStream(fileKunciSementara).use { out ->
                out.write(VERSI_FORMAT_KUNCI.toInt())
                out.write(iv.size)
                out.write(iv)
                out.write(ciphertext)
                out.flush()
                out.fd.sync()
            }

            if (!fileKunciSementara.renameTo(fileKunci)) {
                throw KunciDbError("Gagal memindahkan file kunci secara atomik.")
            }
        } catch (e: KunciDbError) {
            fileKunciSementara.delete()
            throw e
        } catch (e: GeneralSecurityException) {
            fileKunciSementara.delete()
            throw KunciDbError("Gagal mengenkripsi kunci database dengan Android Keystore.", e)
        } catch (e: IOException) {
            fileKunciSementara.delete()
            throw KunciDbError("Gagal menyimpan file kunci database.", e)
        }
    }

    private fun bacaDanBukaKunci(): ByteArray {
        val data = try {
            fileKunci.readBytes()
        } catch (e: IOException) {
            throw KunciDbError("Gagal membaca file kunci database.", e)
        }

        if (data.size < 3) {
            throw KunciDbError("Format file kunci database rusak atau terlalu pendek.")
        }
        val versi = data[0]
        if (versi != VERSI_FORMAT_KUNCI) {
            throw KunciDbError("Versi format file kunci database tidak didukung.")
        }
        val panjangIv = data[1].toInt() and 0xFF
        val batasHeader = 2 + panjangIv
        if (panjangIv == 0 || data.size <= batasHeader) {
            throw KunciDbError("Header IV pada file kunci database tidak valid.")
        }

        val iv = data.copyOfRange(2, batasHeader)
        val ciphertext = data.copyOfRange(batasHeader, data.size)

        return try {
            val kunciUtama = ambilKunciUtamaAtauNull()
                ?: throw KunciDbError("Kunci utama Android Keystore tidak ditemukan.")
            val cipher = Cipher.getInstance(TRANSFORMASI_AES_GCM)
            val spec = GCMParameterSpec(PANJANG_TAG_GCM_BIT, iv)
            cipher.init(Cipher.DECRYPT_MODE, kunciUtama, spec)
            val hasil = cipher.doFinal(ciphertext)
            if (hasil.size != PANJANG_KUNCI_BYTE) {
                hasil.fill(0)
                throw KunciDbError("Panjang kunci database hasil dekripsi tidak valid.")
            }
            hasil
        } catch (e: KunciDbError) {
            throw e
        } catch (e: GeneralSecurityException) {
            throw KunciDbError("Gagal mendekripsi kunci database.", e)
        }
    }

    private fun ambilKunciUtamaAtauNull(): SecretKey? {
        val keyStore = KeyStore.getInstance(PROVIDER_KEYSTORE)
        keyStore.load(null)
        return keyStore.getKey(ALIAS_KUNCI_UTAMA, null) as? SecretKey
    }

    private fun ambilAtauBuatKunciUtama(): SecretKey {
        ambilKunciUtamaAtauNull()?.let { return it }

        val keyGenerator = KeyGenerator.getInstance(
            KeyProperties.KEY_ALGORITHM_AES,
            PROVIDER_KEYSTORE,
        )
        val spec = KeyGenParameterSpec.Builder(
            ALIAS_KUNCI_UTAMA,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setKeySize(256)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .build()
        keyGenerator.init(spec)
        return keyGenerator.generateKey()
    }

    companion object {
        private const val PROVIDER_KEYSTORE = "AndroidKeyStore"
        private const val ALIAS_KUNCI_UTAMA = "ata_db_master_key"
        private const val TRANSFORMASI_AES_GCM = "AES/GCM/NoPadding"
        private const val PANJANG_TAG_GCM_BIT = 128
        private const val PANJANG_KUNCI_BYTE = 32
        private const val VERSI_FORMAT_KUNCI: Byte = 1
        const val NAMA_FILE_DB = "ata.db"
        const val NAMA_FILE_KUNCI = "ata_db_key.bin"
        const val NAMA_FILE_DB_TOKO = "ata_toko.db"
        const val NAMA_FILE_KUNCI_TOKO = "ata_toko_db_key.bin"
        const val NAMA_FILE_SEED_PERANGKAT = "ata_device_seed.bin"

        /** Mode contoh offline (data lama `ata.db` tidak pernah dihapus atau ditimpa). */
        fun dariContext(context: Context): PenyimpanKunciDb {
            return PenyimpanKunciDb(context.noBackupFilesDir, NAMA_FILE_DB, NAMA_FILE_KUNCI)
        }

        /** Mode perangkat terdaftar (`ata_toko.db` dengan file kunci terpisah). */
        fun untukToko(context: Context): PenyimpanKunciDb {
            return PenyimpanKunciDb(context.noBackupFilesDir, NAMA_FILE_DB_TOKO, NAMA_FILE_KUNCI_TOKO)
        }
    }
}

/**
 * Penyimpan seed privat Ed25519 (32 byte) terbungkus Android Keystore (AES-256-GCM),
 * disimpan atomik di `noBackupFilesDir/ata_device_seed.bin`.
 */
class PenyimpanSeedAndroid(private val noBackupDir: File) : PenyimpanSeedEd25519 {
    private val fileSeed = File(noBackupDir, PenyimpanKunciDb.NAMA_FILE_SEED_PERANGKAT)
    private val fileSeedTmp = File(noBackupDir, "${PenyimpanKunciDb.NAMA_FILE_SEED_PERANGKAT}.tmp")

    override fun buatDanSimpanSeedBaru(): ByteArray {
        val seedBaru = ByteArray(PANJANG_SEED_BYTE)
        SecureRandom().nextBytes(seedBaru)
        try {
            simpanAtomik(seedBaru)
            return seedBaru.copyOf()
        } finally {
            seedBaru.fill(0)
        }
    }

    override fun bacaSeed(): ByteArray? {
        if (!fileSeed.exists()) return null
        val data = try {
            fileSeed.readBytes()
        } catch (e: IOException) {
            throw KunciDbError("Gagal membaca file seed perangkat.", e)
        }
        if (data.size < 3 || data[0] != VERSI_FORMAT) {
            throw KunciDbError("Format file seed perangkat tidak valid.")
        }
        val panjangIv = data[1].toInt() and 0xFF
        val batasHeader = 2 + panjangIv
        if (panjangIv == 0 || data.size <= batasHeader) {
            throw KunciDbError("Header IV file seed perangkat tidak valid.")
        }
        val iv = data.copyOfRange(2, batasHeader)
        val ciphertext = data.copyOfRange(batasHeader, data.size)
        return try {
            val ks = KeyStore.getInstance(PROVIDER_KEYSTORE).apply { load(null) }
            val kunciUtama = ks.getKey(ALIAS_KUNCI_UTAMA, null) as? SecretKey
                ?: throw KunciDbError("Kunci utama Android Keystore tidak ditemukan.")
            val cipher = Cipher.getInstance(TRANSFORMASI_AES_GCM)
            cipher.init(Cipher.DECRYPT_MODE, kunciUtama, GCMParameterSpec(PANJANG_TAG_GCM_BIT, iv))
            val hasil = cipher.doFinal(ciphertext)
            if (hasil.size != PANJANG_SEED_BYTE) {
                hasil.fill(0)
                throw KunciDbError("Panjang seed perangkat hasil dekripsi tidak valid.")
            }
            hasil
        } catch (e: KunciDbError) {
            throw e
        } catch (e: GeneralSecurityException) {
            throw KunciDbError("Gagal mendekripsi seed perangkat.", e)
        }
    }

    private fun simpanAtomik(seed: ByteArray) {
        try {
            val ks = KeyStore.getInstance(PROVIDER_KEYSTORE).apply { load(null) }
            val kunciUtama = (ks.getKey(ALIAS_KUNCI_UTAMA, null) as? SecretKey) ?: run {
                val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER_KEYSTORE)
                gen.init(
                    KeyGenParameterSpec.Builder(
                        ALIAS_KUNCI_UTAMA,
                        KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                    )
                        .setKeySize(256)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .build(),
                )
                gen.generateKey()
            }
            val cipher = Cipher.getInstance(TRANSFORMASI_AES_GCM)
            cipher.init(Cipher.ENCRYPT_MODE, kunciUtama)
            val iv = cipher.iv
            val ciphertext = cipher.doFinal(seed)
            if (!noBackupDir.exists() && !noBackupDir.mkdirs()) {
                throw KunciDbError("Gagal menyiapkan folder seed perangkat.")
            }
            FileOutputStream(fileSeedTmp).use { out ->
                out.write(VERSI_FORMAT.toInt())
                out.write(iv.size)
                out.write(iv)
                out.write(ciphertext)
                out.flush()
                out.fd.sync()
            }
            if (!fileSeedTmp.renameTo(fileSeed)) {
                throw KunciDbError("Gagal memindahkan file seed perangkat secara atomik.")
            }
        } catch (e: KunciDbError) {
            fileSeedTmp.delete()
            throw e
        } catch (e: GeneralSecurityException) {
            fileSeedTmp.delete()
            throw KunciDbError("Gagal mengenkripsi seed perangkat dengan Android Keystore.", e)
        } catch (e: IOException) {
            fileSeedTmp.delete()
            throw KunciDbError("Gagal menyimpan file seed perangkat.", e)
        }
    }

    companion object {
        private const val PROVIDER_KEYSTORE = "AndroidKeyStore"
        private const val ALIAS_KUNCI_UTAMA = "ata_db_master_key"
        private const val TRANSFORMASI_AES_GCM = "AES/GCM/NoPadding"
        private const val PANJANG_TAG_GCM_BIT = 128
        private const val PANJANG_SEED_BYTE = 32
        private const val VERSI_FORMAT: Byte = 1

        fun dariContext(context: Context): PenyimpanSeedAndroid {
            return PenyimpanSeedAndroid(context.noBackupFilesDir)
        }
    }
}
