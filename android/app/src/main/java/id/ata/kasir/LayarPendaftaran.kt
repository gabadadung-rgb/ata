package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * Layar Pilihan Awal (hanya muncul pada APK debug ketika mode belum dipilih).
 *
 * Memisahkan `ata.db` (mode contoh offline) dari `ata_toko.db` (mode terdaftar).
 */
@Composable
internal fun LayarPilihanAwal(
    versiCore: String,
    onPilihModeToko: () -> Unit,
    onPilihModeContoh: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .background(AtaColors.Background)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(
                text = "Pilih Mode Aplikasi",
                color = AtaColors.Ink,
                fontSize = 24.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = "Mode contoh memakai database terpisah sehingga data toko asli tidak pernah tercampur.",
                color = AtaColors.Muted,
                fontSize = 14.sp,
                lineHeight = 20.sp,
            )
        }

        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(14.dp),
            color = AtaColors.White,
            border = BorderStroke(1.dp, AtaColors.Border),
        ) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = "Hubungkan ke Toko",
                    color = AtaColors.Ink,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = "Daftarkan perangkat ini dengan memindai QR dari server toko (ata_toko.db).",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp,
                )
                Button(
                    onClick = onPilihModeToko,
                    shape = RoundedCornerShape(12.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Charcoal,
                        contentColor = AtaColors.White,
                    ),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(48.dp),
                ) {
                    Text(
                        text = "Hubungkan ke Toko",
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
        }

        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(14.dp),
            color = AtaColors.White,
            border = BorderStroke(1.dp, AtaColors.Border),
        ) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = "Mode Contoh (Offline)",
                    color = AtaColors.Ink,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = "Khusus build debug untuk mencoba layar kasir tanpa server (ata.db).",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp,
                )
                OutlinedButton(
                    onClick = onPilihModeContoh,
                    shape = RoundedCornerShape(12.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(48.dp),
                ) {
                    Text(
                        text = "Buka Mode Contoh",
                        color = AtaColors.Ink,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
        }

        Spacer(modifier = Modifier.weight(1f))
        Text(
            text = "Ata Core v$versiCore · Build Debug",
            color = AtaColors.SubtleText,
            fontSize = 12.sp,
        )
    }
}

/**
 * Layar pendaftaran perangkat (`4.2b.5d`, `ADR-0029`):
 * cara utama pindai 1 QR lewat kamera, cadangan tempel 1 teks JSON.
 * Wajib menampilkan dialog konfirmasi nama server sebelum mengirim `POST /v1/devices/enroll`.
 */
@Composable
internal fun LayarDaftarPerangkat(
    state: UiKasirState.DaftarPerangkat,
    versiCore: String,
    onUbahTeksManual: (String) -> Unit,
    onProsesTeksQr: (String) -> Unit,
    onKonfirmasiDaftar: () -> Unit,
    onBatalKonfirmasi: () -> Unit,
    onKembaliPilihanAwal: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var tampilkanPemindai by remember { mutableStateOf(false) }

    if (tampilkanPemindai) {
        DialogPemindaiKamera(
            onBarcodeTerbaca = { hasil ->
                tampilkanPemindai = false
                onProsesTeksQr(hasil)
            },
            onTutup = { tampilkanPemindai = false },
        )
    }

    val calonQr = state.calonQr
    if (calonQr != null) {
        AlertDialog(
            onDismissRequest = onBatalKonfirmasi,
            containerColor = AtaColors.White,
            title = {
                Text(
                    text = "Konfirmasi Server Toko",
                    color = AtaColors.Ink,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "Pastikan alamat server di bawah ini benar milik toko Anda sebelum mendaftarkan HP:",
                        color = AtaColors.Muted,
                        fontSize = 13.sp,
                        lineHeight = 19.sp,
                    )
                    Text(
                        text = calonQr.serverUrl,
                        color = AtaColors.Ink,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(AtaColors.SurfaceSubtle)
                            .border(1.dp, AtaColors.Border, RoundedCornerShape(10.dp))
                            .padding(12.dp),
                    )
                    Text(
                        text = "ID Toko: ${calonQr.tenantId}",
                        color = AtaColors.SubtleText,
                        fontSize = 12.sp,
                    )
                }
            },
            confirmButton = {
                Button(
                    onClick = onKonfirmasiDaftar,
                    enabled = !state.sedangMendaftar,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Charcoal,
                        contentColor = AtaColors.White,
                    ),
                ) {
                    Text("Konfirmasi & Daftarkan")
                }
            },
            dismissButton = {
                TextButton(
                    onClick = onBatalKonfirmasi,
                    enabled = !state.sedangMendaftar,
                ) {
                    Text("Batal", color = AtaColors.Ink)
                }
            },
        )
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(AtaColors.Background)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(
            text = "Daftar Perangkat Toko",
            color = AtaColors.Ink,
            fontSize = 22.sp,
            fontWeight = FontWeight.SemiBold,
        )
        Text(
            text = "Pindai QR pendaftaran dari admin toko, atau tempel satu baris teks pendaftaran sebagai cadangan.",
            color = AtaColors.Muted,
            fontSize = 13.sp,
            lineHeight = 19.sp,
        )

        if (state.pesanError != null) {
            BannerError(state.pesanError)
        }
        if (state.pesanInfo != null) {
            BannerInfoPendaftaran(state.pesanInfo)
        }

        if (state.sedangMendaftar) {
            Surface(
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(12.dp),
                color = AtaColors.SurfaceSubtle,
                border = BorderStroke(1.dp, AtaColors.Border),
            ) {
                Row(
                    modifier = Modifier.padding(14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(20.dp),
                        strokeWidth = 2.dp,
                        color = AtaColors.Charcoal,
                    )
                    Text(
                        text = "Sedang mendaftarkan perangkat ke server...",
                        color = AtaColors.Ink,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
        }

        Button(
            onClick = { tampilkanPemindai = true },
            enabled = !state.sedangMendaftar,
            shape = RoundedCornerShape(12.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = AtaColors.Charcoal,
                contentColor = AtaColors.White,
            ),
            modifier = Modifier
                .fillMaxWidth()
                .height(50.dp),
        ) {
            Text(
                text = "Pindai QR Pendaftaran",
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
            )
        }

        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(14.dp),
            color = AtaColors.White,
            border = BorderStroke(1.dp, AtaColors.Border),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = "Cadangan: tempel teks pendaftaran",
                    color = AtaColors.Ink,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                OutlinedTextField(
                    value = state.teksManual,
                    onValueChange = onUbahTeksManual,
                    enabled = !state.sedangMendaftar,
                    label = { Text("Teks JSON pendaftaran") },
                    singleLine = true,
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = AtaColors.Charcoal,
                        unfocusedBorderColor = AtaColors.BorderStrong,
                        focusedContainerColor = AtaColors.SurfaceInput,
                        unfocusedContainerColor = AtaColors.SurfaceInput,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedButton(
                    onClick = { onProsesTeksQr(state.teksManual) },
                    enabled = !state.sedangMendaftar && state.teksManual.isNotBlank(),
                    shape = RoundedCornerShape(12.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(46.dp),
                ) {
                    Text(
                        text = "Periksa & Lanjutkan",
                        color = AtaColors.Ink,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
        }

        if (state.bolehKembaliKePilihanAwal) {
            TextButton(
                onClick = onKembaliPilihanAwal,
                enabled = !state.sedangMendaftar,
                modifier = Modifier.align(Alignment.CenterHorizontally),
            ) {
                Text(
                    text = "Kembali ke Pilihan Awal",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )
            }
        }

        Spacer(modifier = Modifier.weight(1f))
        Text(
            text = "Ata Core v$versiCore",
            color = AtaColors.SubtleText,
            fontSize = 12.sp,
        )
    }
}

/**
 * Layar pemulihan ketika status lokal masih `"mendaftar"` tetapi perangkat belum tercatat di DB.
 */
@Composable
internal fun LayarPulihkanMintaKodeBaru(
    state: UiKasirState.PulihkanMintaKodeBaru,
    versiCore: String,
    onBukaDaftarBaru: () -> Unit,
    onKembaliPilihanAwal: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .background(AtaColors.Background)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(
            text = "Minta Kode Daftar Baru",
            color = AtaColors.Ink,
            fontSize = 22.sp,
            fontWeight = FontWeight.SemiBold,
        )
        BannerError(state.pesanAman)
        Text(
            text = "Kode daftar bersifat sekali pakai. Untuk mencegah bentrok data, jangan gunakan ulang QR lama.",
            color = AtaColors.Muted,
            fontSize = 13.sp,
            lineHeight = 19.sp,
        )
        Button(
            onClick = onBukaDaftarBaru,
            shape = RoundedCornerShape(12.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = AtaColors.Charcoal,
                contentColor = AtaColors.White,
            ),
            modifier = Modifier
                .fillMaxWidth()
                .height(48.dp),
        ) {
            Text(
                text = "Pindai Kode Daftar Baru",
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
            )
        }
        if (state.bolehKembaliKePilihanAwal) {
            TextButton(
                onClick = onKembaliPilihanAwal,
                modifier = Modifier.align(Alignment.CenterHorizontally),
            ) {
                Text(
                    text = "Kembali ke Pilihan Awal",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )
            }
        }
        Spacer(modifier = Modifier.weight(1f))
        Text(
            text = "Ata Core v$versiCore",
            color = AtaColors.SubtleText,
            fontSize = 12.sp,
        )
    }
}

/**
 * Jalan keluar untuk `ERROR_STATUS_ATAU_URL_HILANG` tanpa menghapus data toko.
 *
 * - Bila `deviceRegistered == true && !initialSyncDone`: sediakan "Coba lagi" dan isi ulang
 *   alamat server `https://...` dengan dialog konfirmasi (syarat #1 PR-4).
 * - Bila `!deviceRegistered`: sediakan "Coba lagi" dan "Mulai ulang pendaftaran (kode baru)"
 *   dengan dialog konfirmasi.
 */
@Composable
internal fun LayarPemulihanStatusToko(
    state: UiKasirState.ErrorStatusAtauUrlHilang,
    versiCore: String,
    onCobaLagi: () -> Unit,
    onUbahInputUrl: (String) -> Unit,
    onAjukanKonfirmasiUrl: () -> Unit,
    onKonfirmasiPulihkanUrl: () -> Unit,
    onBatalKonfirmasiUrl: () -> Unit,
    onResetStatusBelumTerdaftar: () -> Unit,
    onKembaliPilihanAwal: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var tampilkanKonfirmasiReset by remember { mutableStateOf(false) }

    val calonUrl = state.calonUrlPulih
    if (calonUrl != null && state.deviceRegistered && !state.initialSyncDone) {
        AlertDialog(
            onDismissRequest = onBatalKonfirmasiUrl,
            containerColor = AtaColors.White,
            title = {
                Text(
                    text = "Konfirmasi Alamat Server",
                    color = AtaColors.Ink,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "Pastikan ini alamat resmi server toko Anda. Data di perangkat tidak akan dihapus.",
                        color = AtaColors.Muted,
                        fontSize = 13.sp,
                        lineHeight = 19.sp,
                    )
                    Text(
                        text = calonUrl,
                        color = AtaColors.Ink,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(AtaColors.SurfaceSubtle)
                            .border(1.dp, AtaColors.Border, RoundedCornerShape(10.dp))
                            .padding(12.dp),
                    )
                }
            },
            confirmButton = {
                Button(
                    onClick = onKonfirmasiPulihkanUrl,
                    enabled = !state.sedangMemproses,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Charcoal,
                        contentColor = AtaColors.White,
                    ),
                ) {
                    Text("Simpan & Lanjutkan")
                }
            },
            dismissButton = {
                TextButton(
                    onClick = onBatalKonfirmasiUrl,
                    enabled = !state.sedangMemproses,
                ) {
                    Text("Batal", color = AtaColors.Ink)
                }
            },
        )
    }

    if (tampilkanKonfirmasiReset && !state.deviceRegistered) {
        AlertDialog(
            onDismissRequest = { tampilkanKonfirmasiReset = false },
            containerColor = AtaColors.White,
            title = {
                Text(
                    text = "Mulai Ulang Pendaftaran?",
                    color = AtaColors.Ink,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            },
            text = {
                Text(
                    text = "Database lokal tidak dihapus. Jika sebelumnya Anda sempat mencoba mendaftar, minta kode daftar baru dari admin.",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp,
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        tampilkanKonfirmasiReset = false
                        onResetStatusBelumTerdaftar()
                    },
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Charcoal,
                        contentColor = AtaColors.White,
                    ),
                ) {
                    Text("Ya, Mulai Ulang")
                }
            },
            dismissButton = {
                TextButton(onClick = { tampilkanKonfirmasiReset = false }) {
                    Text("Batal", color = AtaColors.Ink)
                }
            },
        )
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(AtaColors.Background)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(
            text = "Status Pendaftaran Perlu Dipulihkan",
            color = AtaColors.Ink,
            fontSize = 21.sp,
            fontWeight = FontWeight.SemiBold,
        )
        BannerError(state.pesanAman)
        if (state.pesanError != null) {
            BannerError(state.pesanError)
        }

        OutlinedButton(
            onClick = onCobaLagi,
            enabled = !state.sedangMemproses,
            shape = RoundedCornerShape(12.dp),
            border = BorderStroke(1.dp, AtaColors.BorderStrong),
            modifier = Modifier
                .fillMaxWidth()
                .height(46.dp),
        ) {
            Text(
                text = "Coba lagi",
                color = AtaColors.Ink,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
            )
        }

        if (state.deviceRegistered && !state.initialSyncDone) {
            Surface(
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(14.dp),
                color = AtaColors.White,
                border = BorderStroke(1.dp, AtaColors.Border),
            ) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text(
                        text = "Isi ulang alamat server toko",
                        color = AtaColors.Ink,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        text = "Masukkan hanya alamat server HTTPS resmi milik toko Anda. Tidak perlu kode daftar baru.",
                        color = AtaColors.Muted,
                        fontSize = 13.sp,
                        lineHeight = 19.sp,
                    )
                    OutlinedTextField(
                        value = state.inputUrl,
                        onValueChange = onUbahInputUrl,
                        enabled = !state.sedangMemproses,
                        label = { Text("https://toko.contoh.id") },
                        singleLine = true,
                        colors = OutlinedTextFieldDefaults.colors(
                            focusedBorderColor = AtaColors.Charcoal,
                            unfocusedBorderColor = AtaColors.BorderStrong,
                            focusedContainerColor = AtaColors.SurfaceInput,
                            unfocusedContainerColor = AtaColors.SurfaceInput,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Button(
                        onClick = onAjukanKonfirmasiUrl,
                        enabled = !state.sedangMemproses && state.inputUrl.isNotBlank(),
                        shape = RoundedCornerShape(12.dp),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = AtaColors.Charcoal,
                            contentColor = AtaColors.White,
                        ),
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(48.dp),
                    ) {
                        Text(
                            text = "Lanjutkan",
                            fontSize = 15.sp,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                }
            }
        } else if (!state.deviceRegistered) {
            Button(
                onClick = { tampilkanKonfirmasiReset = true },
                enabled = !state.sedangMemproses,
                shape = RoundedCornerShape(12.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = AtaColors.Charcoal,
                    contentColor = AtaColors.White,
                ),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Text(
                    text = "Mulai ulang pendaftaran (kode baru)",
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }

        if (state.bolehKembaliKePilihanAwal) {
            TextButton(
                onClick = onKembaliPilihanAwal,
                enabled = !state.sedangMemproses,
                modifier = Modifier.align(Alignment.CenterHorizontally),
            ) {
                Text(
                    text = "Kembali ke Pilihan Awal",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )
            }
        }

        Spacer(modifier = Modifier.weight(1f))
        Text(
            text = "Ata Core v$versiCore",
            color = AtaColors.SubtleText,
            fontSize = 12.sp,
        )
    }
}

/**
 * Layar **"Menyiapkan data toko..."** (`ADR-0029` poin 9):
 * tanpa tombol unduh manual, otomatis coba lagi sampai `initialSyncDone == true`.
 */
@Composable
internal fun LayarMenyiapkanDataToko(
    state: UiKasirState.MenyiapkanDataToko,
    versiCore: String,
    modifier: Modifier = Modifier,
) {
    val sync = state.viewState.sync
    Column(
        modifier = modifier
            .fillMaxSize()
            .background(AtaColors.Background)
            .padding(horizontal = 24.dp, vertical = 28.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        CircularProgressIndicator(
            modifier = Modifier.size(44.dp),
            strokeWidth = 3.dp,
            color = AtaColors.Charcoal,
        )
        Spacer(modifier = Modifier.height(20.dp))
        Text(
            text = "Menyiapkan data toko...",
            color = AtaColors.Ink,
            fontSize = 21.sp,
            fontWeight = FontWeight.SemiBold,
        )
        Spacer(modifier = Modifier.height(8.dp))
        Text(
            text = "Aplikasi sedang mengunduh data awal secara otomatis dan akan melanjutkan ke layar masuk setelah selesai.",
            color = AtaColors.Muted,
            fontSize = 13.sp,
            lineHeight = 19.sp,
        )
        Spacer(modifier = Modifier.height(18.dp))

        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(12.dp),
            color = AtaColors.White,
            border = BorderStroke(1.dp, AtaColors.Border),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = "Halaman selesai: ${sync.downlinkPagesDone}",
                    color = AtaColors.Ink,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                Text(
                    text = "Perubahan diterima: ${sync.downlinkChangesDone}",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )
                if (sync.downlinkLastErrorCode != null) {
                    Text(
                        text = "Koneksi sedang terganggu. Sistem mencoba lagi otomatis...",
                        color = AtaColors.ErrorText,
                        fontSize = 12.sp,
                    )
                }
            }
        }

        if (state.pesanPeringatan != null) {
            Spacer(modifier = Modifier.height(12.dp))
            BannerInfoPendaftaran(state.pesanPeringatan)
        }

        Spacer(modifier = Modifier.height(20.dp))
        Text(
            text = "Ata Core v$versiCore",
            color = AtaColors.SubtleText,
            fontSize = 12.sp,
        )
    }
}

/**
 * Peringatan non-blocking ketika perangkat sudah terdaftar dan `initialSyncDone == true`,
 * tetapi status/URL rusak (syarat #2 PR-4). Antrean tidak dihapus; pengguna tetap bisa berjualan.
 */
@Composable
internal fun BannerSinkronBerhenti(
    onCobaLagi: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(AtaColors.ErrorBg)
            .border(1.dp, AtaColors.ErrorBorder)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = "Sinkron berhenti. Anda tetap bisa berjualan; antrean tidak dihapus.",
            color = AtaColors.ErrorText,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier
                .weight(1f)
                .padding(end = 8.dp),
        )
        OutlinedButton(
            onClick = onCobaLagi,
            shape = RoundedCornerShape(8.dp),
            border = BorderStroke(1.dp, AtaColors.ErrorBorder),
            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
            modifier = Modifier.height(32.dp),
        ) {
            Text(
                text = "Coba lagi",
                color = AtaColors.ErrorText,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

@Composable
private fun BannerInfoPendaftaran(pesan: String) {
    Text(
        text = pesan,
        color = AtaColors.AccentText,
        fontSize = 13.sp,
        lineHeight = 18.sp,
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(AtaColors.AccentSoft)
            .border(1.dp, AtaColors.AccentBorder, RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp),
    )
}
