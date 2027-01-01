package id.ata.kasir

import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.rules.ExternalResource
import org.junit.rules.TestRule

/**
 * Membersihkan database lokal dan berkas kunci terbungkus sebelum setiap tes instrumentasi
 * agar hasil tes tidak pernah bergantung pada urutan eksekusi.
 */
object PembersihDataUji {
    fun rule(): TestRule = object : ExternalResource() {
        override fun before() {
            bersihkan()
        }
    }

    fun bersihkan() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val dir = ctx.noBackupFilesDir ?: return
        val dirDb = File(dir, "db")
        if (dirDb.exists()) {
            dirDb.deleteRecursively()
        }
        dir.listFiles()?.forEach { berkas ->
            if (berkas.isFile && berkas.name.endsWith(".wrap")) {
                berkas.delete()
            }
        }
    }
}
