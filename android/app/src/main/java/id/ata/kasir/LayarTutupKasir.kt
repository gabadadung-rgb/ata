package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import uniffi.ata_ffi.FfiLastCloseView
import uniffi.ata_ffi.FfiViewState

/**
 * Layar Tutup kasir (tugas 2.5).
 *
 * UI tidak menghitung kas seharusnya maupun selisih.
 * Seluruh nilai uang dibaca langsung dari `ata-core` (`FfiSessionView` dan `FfiLastCloseView`).
 */
@Composable
internal fun LayarTutupKasir(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    versiCore: String,
    onTutupKasir: (String, String) -> Unit,
    onKembaliKeJual: () -> Unit,
    onLogout: () -> Unit,
    onBukaPilihTema: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val kasir = state.cashier
    val sesi = state.session
    val hanyaTutupShift = kasir?.hanyaTutupShift == true

    var teksDihitung by remember { mutableStateOf("") }
    var teksDisetor by remember { mutableStateOf("") }
    var tampilKonfirmasi by remember { mutableStateOf(false) }

    if (tampilKonfirmasi) {
        AlertDialog(
            onDismissRequest = { tampilKonfirmasi = false },
            containerColor = AtaColors.White,
            title = {
                Text(
                    text = "Tutup sesi kasir?",
                    color = AtaColors.Ink,
                    fontWeight = FontWeight.SemiBold,
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        text = "Pastikan jumlah uang fisik di laci sudah benar. Sesi yang sudah ditutup tidak dapat diubah lagi.",
                        color = AtaColors.Muted,
                        fontSize = 13.sp,
                    )
                    if (state.openCartCount > 0uL) {
                        Text(
                            text = "Perhatian: ${state.openCartCount} keranjang yang masih terbuka akan dibatalkan otomatis saat tutup kasir.",
                            color = AtaColors.ErrorText,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                    Spacer(modifier = Modifier.height(4.dp))
                    BarisNominalTabular(
                        label = "Uang dihitung",
                        nilai = "Rp ${formatAngkaRibuan(teksDihitung.toLongOrNull() ?: 0L)}",
                    )
                    BarisNominalTabular(
                        label = "Uang disetor",
                        nilai = "Rp ${formatAngkaRibuan(teksDisetor.toLongOrNull() ?: 0L)}",
                    )
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        tampilKonfirmasi = false
                        onTutupKasir(teksDihitung, teksDisetor)
                    },
                    enabled = !sibuk,
                    shape = RoundedCornerShape(10.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Accent,
                        contentColor = AtaColors.White,
                    ),
                ) {
                    Text(text = "Ya, Tutup Kasir", fontWeight = FontWeight.SemiBold)
                }
            },
            dismissButton = {
                TextButton(
                    onClick = { tampilKonfirmasi = false },
                    enabled = !sibuk,
                ) {
                    Text(text = "Batal", color = AtaColors.Muted)
                }
            },
        )
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                HeaderMerek(
                    online = state.sync.online,
                    storeCode = state.storeCode,
                    deviceCode = state.deviceCode,
                    labelStatusKustom = "Tutup Sesi",
                    modifier = Modifier.weight(1f),
                )
                Spacer(modifier = Modifier.width(8.dp))
                TombolTemaKecil(onClick = onBukaPilihTema)
            }

            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = "Tutup kasir",
                    color = AtaColors.Ink,
                    fontSize = 26.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.6).sp,
                )
                Text(
                    text = "Cocokkan uang fisik di laci sebelum mengakhiri sesi kasir.",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                )
            }

            if (state.sync.unsentCount > 0uL) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(AtaColors.SurfaceSubtle)
                        .border(1.dp, AtaColors.BorderStrong, RoundedCornerShape(12.dp))
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(
                        text = "Perhatian: ${state.sync.unsentCount} catatan belum terkirim",
                        color = AtaColors.Ink,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        text = "Data tetap aman tersimpan di perangkat dan akan dikirim saat online.",
                        color = AtaColors.Muted,
                        fontSize = 12.sp,
                    )
                }
            }

            if (state.openCartCount > 0uL) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(AtaColors.ErrorBg)
                        .border(1.dp, AtaColors.ErrorBorder, RoundedCornerShape(12.dp))
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(
                        text = "Perhatian: ${state.openCartCount} keranjang masih terbuka",
                        color = AtaColors.ErrorText,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        text = "Keranjang yang masih terbuka akan dibatalkan otomatis saat tutup kasir. Keranjang ditahan tetap disimpan.",
                        color = AtaColors.ErrorText,
                        fontSize = 12.sp,
                    )
                }
            }

            KartuUtama {
                Text(
                    text = "RINGKASAN SESI",
                    color = AtaColors.Muted,
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = 0.8.sp,
                )
                BarisRingkasan("Kasir aktif", kasir?.name ?: "-")
                HorizontalDivider(color = AtaColors.Border)
                BarisRingkasan("Peran", kasir?.role?.let(::labelPeran) ?: "-")
                HorizontalDivider(color = AtaColors.Border)
                BarisRingkasan("Tanggal bisnis", formatTanggalBisnis(sesi?.businessDate))
                HorizontalDivider(color = AtaColors.Border)
                BarisNominalTabular(
                    label = "Modal awal",
                    nilai = "Rp ${formatAngkaRibuan(sesi?.openingCash ?: 0L)}",
                )
                HorizontalDivider(color = AtaColors.Border)
                BarisNominalTabular(
                    label = "Kas seharusnya",
                    nilai = "Rp ${formatAngkaRibuan(sesi?.expectedCash ?: 0L)}",
                    tebal = true,
                    sorot = true,
                )
            }

            KartuUtama {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "UANG DIHITUNG (RUPIAH)",
                        color = AtaColors.Muted,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = 0.8.sp,
                    )
                    OutlinedTextField(
                        value = teksDihitung,
                        onValueChange = { input ->
                            if (input.all { it.isDigit() }) {
                                teksDihitung = input
                            }
                        },
                        prefix = {
                            Text(
                                text = "Rp ",
                                color = AtaColors.Muted,
                                fontWeight = FontWeight.Medium,
                            )
                        },
                        placeholder = {
                            Text(
                                text = "Contoh: 250000",
                                color = AtaColors.SubtleText,
                            )
                        },
                        singleLine = true,
                        enabled = !sibuk,
                        textStyle = TextStyle(
                            color = AtaColors.Ink,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold,
                            fontFeatureSettings = "tnum",
                        ),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        shape = RoundedCornerShape(12.dp),
                        colors = warnaFieldMatte(),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }

                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text(
                            text = "UANG DISETOR (RUPIAH)",
                            color = AtaColors.Muted,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            letterSpacing = 0.8.sp,
                        )
                        OutlinedButton(
                            onClick = { teksDisetor = teksDihitung },
                            enabled = !sibuk && teksDihitung.isNotEmpty(),
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.BorderStrong),
                            modifier = Modifier.height(30.dp),
                        ) {
                            Text(
                                text = "Setor Semua",
                                color = AtaColors.AccentText,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold,
                            )
                        }
                    }
                    OutlinedTextField(
                        value = teksDisetor,
                        onValueChange = { input ->
                            if (input.all { it.isDigit() }) {
                                teksDisetor = input
                            }
                        },
                        prefix = {
                            Text(
                                text = "Rp ",
                                color = AtaColors.Muted,
                                fontWeight = FontWeight.Medium,
                            )
                        },
                        placeholder = {
                            Text(
                                text = "Contoh: 200000",
                                color = AtaColors.SubtleText,
                            )
                        },
                        singleLine = true,
                        enabled = !sibuk,
                        textStyle = TextStyle(
                            color = AtaColors.Ink,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold,
                            fontFeatureSettings = "tnum",
                        ),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        shape = RoundedCornerShape(12.dp),
                        colors = warnaFieldMatte(),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }

                if (pesanError != null) {
                    BannerError(pesanError)
                }

                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    TombolUtama(
                        teks = "Tutup kasir",
                        sibuk = sibuk,
                        enabled = sesi != null && teksDihitung.isNotEmpty() && teksDisetor.isNotEmpty(),
                        onClick = { tampilKonfirmasi = true },
                    )
                    if (hanyaTutupShift) {
                        TombolSekunder(
                            teks = "Keluar (Logout)",
                            enabled = !sibuk,
                            onClick = onLogout,
                        )
                    } else {
                        TombolSekunder(
                            teks = "Kembali ke Jual",
                            enabled = !sibuk,
                            onClick = onKembaliKeJual,
                        )
                    }
                }
            }
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            FooterKeamanan(versiCore)
        }
    }
}

/**
 * Ringkasan hasil tutup kasir yang ditampilkan segera setelah sesi berhasil ditutup.
 *
 * Selisih dibaca langsung dari `lastClose.difference` (dihitung oleh `ata-core`).
 */
@Composable
internal fun LayarHasilTutupKasir(
    state: FfiViewState,
    lastClose: FfiLastCloseView,
    sibuk: Boolean,
    pesanError: String?,
    versiCore: String,
    onBukaSesiBaru: () -> Unit,
    onLogout: () -> Unit,
    onBukaPilihTema: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val kasir = state.cashier
    val selisih = lastClose.difference
    val labelSelisih: String
    val teksSelisih: String
    val warnaBgSelisih = when {
        selisih == 0L -> AtaColors.SuccessBg
        selisih > 0L -> AtaColors.AccentSoft
        else -> AtaColors.ErrorBg
    }
    val warnaBorderSelisih = when {
        selisih == 0L -> AtaColors.SuccessBorder
        selisih > 0L -> AtaColors.AccentBorder
        else -> AtaColors.ErrorBorder
    }
    val warnaTeksSelisih = when {
        selisih == 0L -> AtaColors.SuccessText
        selisih > 0L -> AtaColors.AccentText
        else -> AtaColors.ErrorText
    }
    when {
        selisih == 0L -> {
            labelSelisih = "Pas"
            teksSelisih = "Rp 0"
        }
        selisih > 0L -> {
            labelSelisih = "Lebih"
            teksSelisih = "+Rp ${formatAngkaRibuan(selisih)}"
        }
        else -> {
            labelSelisih = "Kurang"
            teksSelisih = "-Rp ${formatAngkaRibuan(abs(selisih))}"
        }
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                HeaderMerek(
                    online = state.sync.online,
                    storeCode = state.storeCode,
                    deviceCode = state.deviceCode,
                    labelStatusKustom = "Sesi Ditutup",
                    statusPositif = true,
                    modifier = Modifier.weight(1f),
                )
                Spacer(modifier = Modifier.width(8.dp))
                TombolTemaKecil(onClick = onBukaPilihTema)
            }

            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = "Tutup kasir selesai",
                    color = AtaColors.Ink,
                    fontSize = 26.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.6).sp,
                )
                Text(
                    text = "Hasil penutupan sesi sudah tercatat permanen di perangkat ini.",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                )
            }

            KartuUtama {
                BarisRingkasan("Kasir", kasir?.name ?: "-")
                HorizontalDivider(color = AtaColors.Border)
                BarisNominalTabular(
                    label = "Kas seharusnya",
                    nilai = "Rp ${formatAngkaRibuan(lastClose.expectedCash)}",
                )
                HorizontalDivider(color = AtaColors.Border)
                BarisNominalTabular(
                    label = "Uang dihitung",
                    nilai = "Rp ${formatAngkaRibuan(lastClose.countedCash)}",
                )
                HorizontalDivider(color = AtaColors.Border)
                BarisNominalTabular(
                    label = "Uang disetor",
                    nilai = "Rp ${formatAngkaRibuan(lastClose.depositedCash)}",
                )

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(warnaBgSelisih)
                        .border(1.dp, warnaBorderSelisih, RoundedCornerShape(12.dp))
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column {
                        Text(
                            text = "Selisih kas",
                            color = warnaTeksSelisih,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium,
                        )
                        PillStatus(
                            teks = labelSelisih,
                            warnaBg = AtaColors.White,
                            warnaBorder = warnaBorderSelisih,
                            warnaTeks = warnaTeksSelisih,
                        )
                    }
                    Text(
                        text = teksSelisih,
                        color = warnaTeksSelisih,
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        style = TextStyle(fontFeatureSettings = "tnum"),
                    )
                }

                HorizontalDivider(color = AtaColors.Border)
                BarisRingkasan("Belum terkirim", "${state.sync.unsentCount} catatan")

                if (pesanError != null) {
                    BannerError(pesanError)
                }

                Spacer(modifier = Modifier.height(4.dp))
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    TombolUtama(
                        teks = "Buka sesi baru",
                        sibuk = sibuk,
                        enabled = true,
                        onClick = onBukaSesiBaru,
                    )
                    TombolSekunder(
                        teks = "Keluar (Logout)",
                        enabled = !sibuk,
                        onClick = onLogout,
                    )
                }
            }
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            FooterKeamanan(versiCore)
        }
    }
}

@Composable
private fun BarisNominalTabular(
    label: String,
    nilai: String,
    tebal: Boolean = false,
    sorot: Boolean = false,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = label,
            color = if (sorot) AtaColors.Ink else AtaColors.Muted,
            fontSize = 13.sp,
            fontWeight = if (tebal) FontWeight.SemiBold else FontWeight.Normal,
        )
        Text(
            text = nilai,
            color = if (sorot) AtaColors.AccentText else AtaColors.Ink,
            fontSize = if (tebal) 16.sp else 14.sp,
            fontWeight = if (tebal) FontWeight.Bold else FontWeight.Medium,
            style = TextStyle(fontFeatureSettings = "tnum"),
        )
    }
}
