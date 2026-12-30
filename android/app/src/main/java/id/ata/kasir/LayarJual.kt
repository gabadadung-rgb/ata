package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.ata_ffi.FfiCartLineView
import uniffi.ata_ffi.FfiCartView
import uniffi.ata_ffi.FfiHeldCartSummary
import uniffi.ata_ffi.FfiSearchItemView
import uniffi.ata_ffi.FfiViewState

// Konstanta skala milli kini berada di ata-ffi (satuSatuanMilliFfi / ubahQtyStepperMilliFfi).

/**
 * Layar Jual (tugas 2.3–2.4) dengan:
 * - Satu kotak pencarian & scan barcode terpadu + tombol Kamera di sebelahnya.
 * - Area keranjang dominan dengan stepper jumlah lembut dan angka rata (`tnum`).
 * - Tata letak terbagi (split) responsif untuk HP maupun tablet.
 *
 * UI tidak menghitung subtotal, diskon, pajak, atau total; seluruh angka dibaca dari `ata-core`.
 */
@Composable
internal fun LayarJual(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    versiCore: String,
    onMuatDaftarAwal: () -> Unit,
    onPindaiBarcode: (String) -> Unit,
    onPindaiAtauCari: (String, (Boolean) -> Unit) -> Unit,
    onCariProduk: (String, UInt) -> Unit,
    onTambahProduk: (ByteArray) -> Unit,
    onUbahJumlah: (Long, Long, Long) -> Unit,
    onHapusBaris: (Long, Long) -> Unit,
    onTahanKeranjang: (ByteArray, Long) -> Unit,
    onLanjutkanKeranjang: (ByteArray, Long) -> Unit,
    onBatalkanKeranjang: (ByteArray, Long) -> Unit,
    onBayar: () -> Unit,
    onTutupKasir: () -> Unit,
    onStatusSinkron: () -> Unit,
    onBukaPilihTema: () -> Unit,
    onLogout: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var teksCari by remember(state.search.query) { mutableStateOf(state.search.query) }
    var bukaKamera by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        if (state.search.items.isEmpty() && state.search.query.isEmpty()) {
            onMuatDaftarAwal()
        }
    }

    LaunchedEffect(teksCari) {
        kotlinx.coroutines.delay(120L)
        if (teksCari != state.search.query) {
            onCariProduk(teksCari, 0u)
        }
    }

    if (bukaKamera) {
        DialogPemindaiKamera(
            onBarcodeTerbaca = { kode ->
                bukaKamera = false
                teksCari = ""
                onPindaiBarcode(kode)
            },
            onTutup = { bukaKamera = false },
        )
    }

    BoxWithConstraints(
        modifier = modifier.fillMaxSize(),
    ) {
        val layarLebar = maxWidth >= 600.dp
        val modePendek = maxHeight < 500.dp

        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(
                    horizontal = if (modePendek) 12.dp else 14.dp,
                    vertical = if (modePendek) 6.dp else 10.dp,
                ),
            verticalArrangement = Arrangement.spacedBy(if (modePendek) 6.dp else 10.dp),
        ) {
            HeaderJualRingkas(
                state = state,
                sibuk = sibuk,
                modePendek = modePendek,
                layarLebar = layarLebar,
                onTutupKasir = onTutupKasir,
                onStatusSinkron = onStatusSinkron,
                onBukaPilihTema = onBukaPilihTema,
                onLogout = onLogout,
            )

            val pesanUnduhUlang = when {
                state.sync.downlinkUpdateRequired ->
                    "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata. Penjualan tetap tersimpan aman."
                state.sync.downlinkLastErrorCode == "EMPTY_RESYNC_DATA" ->
                    "Data barang dari pusat Ata kosong. Sementara pakai data lama, silakan hubungi tim Ata."
                state.sync.downlinkResyncing && state.sync.initialSyncDone ->
                    "Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."
                else -> null
            }
            if (pesanUnduhUlang != null) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(AtaColors.SurfaceSubtle)
                        .border(1.dp, AtaColors.BorderStrong, RoundedCornerShape(10.dp))
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                ) {
                    Text(
                        text = pesanUnduhUlang,
                        color = AtaColors.Ink,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }

            if (pesanError != null) {
                BannerError(pesanError)
            }

            if (state.priceChanges.isNotEmpty()) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(AtaColors.SurfaceSubtle)
                        .border(1.dp, AtaColors.BorderStrong, RoundedCornerShape(10.dp))
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(
                        text = "Harga barang diperbarui:",
                        color = AtaColors.Ink,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    state.priceChanges.forEach { ubah ->
                        Text(
                            text = "${ubah.name}: Rp ${formatAngkaRibuan(ubah.oldPrice)} → Rp ${formatAngkaRibuan(ubah.newPrice)}",
                            color = AtaColors.Muted,
                            fontSize = 12.sp,
                        )
                    }
                }
            }

            if (layarLebar) {
                // Tata letak 2 kolom berdampingan untuk tablet/layar lebar.
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(if (modePendek) 10.dp else 12.dp),
                ) {
                    Column(
                        modifier = Modifier
                            .weight(0.40f)
                            .fillMaxHeight(),
                        verticalArrangement = Arrangement.spacedBy(if (modePendek) 6.dp else 10.dp),
                    ) {
                        BilahPencarianTerpadu(
                            teksCari = teksCari,
                            onUbahCari = { teksCari = it },
                            onSubmit = { kode ->
                                onPindaiAtauCari(kode) { berhasilScan ->
                                    if (berhasilScan) teksCari = ""
                                }
                            },
                            onBukaKamera = { bukaKamera = true },
                            state = state,
                            sibuk = sibuk,
                            onCariProduk = onCariProduk,
                            onTambahProduk = { productId ->
                                onTambahProduk(productId)
                            },
                            modeTablet = true,
                            modePendek = modePendek,
                            modifier = Modifier.weight(1f),
                        )

                        if (state.heldCarts.isNotEmpty()) {
                            BagianKeranjangDitahan(
                                heldCarts = state.heldCarts,
                                sibuk = sibuk,
                                onLanjutkan = onLanjutkanKeranjang,
                                onBatalkan = onBatalkanKeranjang,
                            )
                        }
                    }

                    PanelKeranjangDominan(
                        cart = state.cart,
                        sibuk = sibuk,
                        modePendek = modePendek,
                        onUbahJumlah = onUbahJumlah,
                        onHapusBaris = onHapusBaris,
                        onTahanKeranjang = onTahanKeranjang,
                        onBatalkanKeranjang = onBatalkanKeranjang,
                        onBayar = onBayar,
                        modifier = Modifier
                            .weight(0.60f)
                            .fillMaxHeight(),
                    )
                }
            } else {
                // Tata letak atas-bawah terbagi untuk HP:
                // Atas sangat ringkas (1 kotak cari/scan + chip cepat), tengah dominan (keranjang).
                BilahPencarianTerpadu(
                    teksCari = teksCari,
                    onUbahCari = { teksCari = it },
                    onSubmit = { kode ->
                        onPindaiAtauCari(kode) { berhasilScan ->
                            if (berhasilScan) teksCari = ""
                        }
                    },
                    onBukaKamera = { bukaKamera = true },
                    state = state,
                    sibuk = sibuk,
                    onCariProduk = onCariProduk,
                    onTambahProduk = { productId ->
                        teksCari = ""
                        onTambahProduk(productId)
                    },
                    modeTablet = false,
                    modePendek = modePendek,
                    modifier = Modifier.fillMaxWidth(),
                )

                if (state.heldCarts.isNotEmpty()) {
                    BagianKeranjangDitahan(
                        heldCarts = state.heldCarts,
                        sibuk = sibuk,
                        onLanjutkan = onLanjutkanKeranjang,
                        onBatalkan = onBatalkanKeranjang,
                    )
                }

                PanelKeranjangDominan(
                    cart = state.cart,
                    sibuk = sibuk,
                    modePendek = modePendek,
                    onUbahJumlah = onUbahJumlah,
                    onHapusBaris = onHapusBaris,
                    onTahanKeranjang = onTahanKeranjang,
                    onBatalkanKeranjang = onBatalkanKeranjang,
                    onBayar = onBayar,
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                )
            }

            if (!modePendek) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.Center,
                ) {
                    FooterKeamanan(versiCore)
                }
            }
        }
    }
}

@Composable
private fun HeaderJualRingkas(
    state: FfiViewState,
    sibuk: Boolean,
    modePendek: Boolean,
    layarLebar: Boolean,
    onTutupKasir: () -> Unit,
    onStatusSinkron: () -> Unit,
    onBukaPilihTema: () -> Unit,
    onLogout: () -> Unit,
) {
    val ukuranLogo = if (modePendek) 30.dp else 34.dp
    val tinggiTombol = if (modePendek) 30.dp else 34.dp

    val identitas: @Composable (Modifier) -> Unit = { modifier ->
        Row(
            modifier = modifier,
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(ukuranLogo)
                    .clip(RoundedCornerShape(if (modePendek) 8.dp else 10.dp))
                    .background(AtaColors.Accent),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = "A",
                    color = AtaColors.White,
                    fontSize = if (modePendek) 14.sp else 16.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            Column(modifier = Modifier.weight(1f)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        text = state.storeCode.ifBlank { "Ata Kasir" },
                        color = AtaColors.Ink,
                        fontSize = if (modePendek) 14.sp else 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = (-0.2).sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    PillStatus(
                        teks = if (state.sync.online) "Online" else "Offline",
                        warnaBg = AtaColors.SurfaceSubtle,
                        warnaBorder = AtaColors.Border,
                        warnaTeks = AtaColors.Muted,
                        warnaTitik = if (state.sync.online) AtaColors.Accent else AtaColors.OfflineDot,
                    )
                }
                Text(
                    text = "${state.cashier?.name ?: "-"} · Belum kirim: ${state.sync.unsentCount}",
                    color = AtaColors.Muted,
                    fontSize = 11.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }

    val tombolAksi: @Composable () -> Unit = {
        TombolTemaKecil(onClick = onBukaPilihTema)
        OutlinedButton(
            onClick = onStatusSinkron,
            enabled = !sibuk,
            shape = RoundedCornerShape(10.dp),
            border = BorderStroke(1.dp, AtaColors.Border),
            contentPadding = PaddingValues(horizontal = 9.dp, vertical = 0.dp),
            modifier = Modifier.height(tinggiTombol),
        ) {
            Text(
                text = "Status",
                color = AtaColors.Ink,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
            )
        }
        OutlinedButton(
            onClick = onTutupKasir,
            enabled = !sibuk,
            shape = RoundedCornerShape(10.dp),
            border = BorderStroke(1.dp, AtaColors.AccentBorder),
            contentPadding = PaddingValues(horizontal = 9.dp, vertical = 0.dp),
            modifier = Modifier.height(tinggiTombol),
        ) {
            Text(
                text = "Tutup",
                color = AtaColors.AccentText,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
        OutlinedButton(
            onClick = onLogout,
            enabled = !sibuk,
            shape = RoundedCornerShape(10.dp),
            border = BorderStroke(1.dp, AtaColors.Border),
            contentPadding = PaddingValues(horizontal = 9.dp, vertical = 0.dp),
            modifier = Modifier.height(tinggiTombol),
        ) {
            Text(text = "Keluar", color = AtaColors.Ink, fontSize = 12.sp, fontWeight = FontWeight.Medium)
        }
    }

    if (layarLebar) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            identitas(Modifier.weight(1f))
            Spacer(modifier = Modifier.width(6.dp))
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                tombolAksi()
            }
        }
    } else {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            identitas(Modifier.fillMaxWidth())
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End),
            ) {
                tombolAksi()
            }
        }
    }
}

@Composable
internal fun TombolTemaKecil(onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .height(34.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(AtaColors.White)
            .border(BorderStroke(1.dp, AtaColors.Border), RoundedCornerShape(10.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        Box(
            modifier = Modifier
                .size(12.dp)
                .clip(CircleShape)
                .background(AtaColors.Accent),
        )
        Text(
            text = "Tema",
            color = AtaColors.Ink,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
        )
    }
}

/**
 * Satu kotak terpadu untuk scan barcode (scanner fisik / ketik kode + Enter)
 * maupun pencarian nama/SKU barang secara instan.
 */
@Composable
private fun BilahPencarianTerpadu(
    teksCari: String,
    onUbahCari: (String) -> Unit,
    onSubmit: (String) -> Unit,
    onBukaKamera: () -> Unit,
    state: FfiViewState,
    sibuk: Boolean,
    onCariProduk: (String, UInt) -> Unit,
    onTambahProduk: (ByteArray) -> Unit,
    modeTablet: Boolean,
    modePendek: Boolean = false,
    modifier: Modifier = Modifier,
) {
    val sedangMencari = teksCari.trim().isNotEmpty()
    val placeholderTeks = if (modePendek || modeTablet) {
        "Scan / cari barang..."
    } else {
        "Scan barcode atau cari barang..."
    }

    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(if (modePendek) 6.dp else 8.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedTextField(
                value = teksCari,
                onValueChange = onUbahCari,
                placeholder = {
                    Text(
                        text = placeholderTeks,
                        color = AtaColors.SubtleText,
                        fontSize = 13.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                trailingIcon = {
                    if (teksCari.isNotEmpty()) {
                        OutlinedButton(
                            onClick = { onUbahCari("") },
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.Border),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                            modifier = Modifier
                                .padding(end = 6.dp)
                                .height(28.dp),
                        ) {
                            Text(text = "Hapus", color = AtaColors.Muted, fontSize = 11.sp)
                        }
                    }
                },
                singleLine = true,
                enabled = !sibuk,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(
                    onSearch = {
                        val bersih = teksCari.trim()
                        if (bersih.isNotEmpty() && !sibuk) onSubmit(bersih)
                    },
                ),
                shape = RoundedCornerShape(14.dp),
                colors = warnaFieldMatte(),
                modifier = Modifier.weight(1f),
            )
            Surface(
                modifier = Modifier
                    .height(if (modePendek) 48.dp else 54.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .clickable(enabled = !sibuk, onClick = onBukaKamera),
                shape = RoundedCornerShape(14.dp),
                color = AtaColors.AccentSoft,
                border = BorderStroke(1.dp, AtaColors.AccentBorder),
            ) {
                Box(
                    modifier = Modifier.padding(horizontal = if (modePendek) 11.dp else 14.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = "Kamera",
                        color = AtaColors.AccentText,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
        }

        if (modeTablet) {
            Surface(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
                shape = RoundedCornerShape(16.dp),
                color = AtaColors.White,
                border = BorderStroke(1.dp, AtaColors.Border),
            ) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    LabelBagian(if (sedangMencari) "HASIL PENCARIAN" else "DAFTAR BARANG")
                    if (state.search.items.isEmpty()) {
                        Text(
                            text = "Barang tidak ditemukan.",
                            color = AtaColors.Muted,
                            fontSize = 12.sp,
                        )
                    } else {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .weight(1f)
                                .verticalScroll(rememberScrollState()),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            state.search.items.forEach { item ->
                                BarisHasilCari(
                                    item = item,
                                    sibuk = sibuk,
                                    onTambah = { onTambahProduk(item.productId) },
                                )
                            }
                        }
                    }
                    KontrolHalamanCari(state = state, sibuk = sibuk, onCariProduk = onCariProduk)
                }
            }
        } else if (sedangMencari) {
            // Saat kasir mengetik di HP, tampilkan dropdown hasil ringkas tepat di bawah kotak.
            Surface(
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(14.dp),
                color = AtaColors.White,
                border = BorderStroke(1.dp, AtaColors.Border),
            ) {
                if (state.search.items.isEmpty()) {
                    Text(
                        text = "Barang tidak ditemukan.",
                        color = AtaColors.Muted,
                        fontSize = 12.sp,
                        modifier = Modifier.padding(12.dp),
                    )
                } else {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(max = 180.dp)
                            .verticalScroll(rememberScrollState())
                            .padding(8.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        state.search.items.forEach { item ->
                            BarisHasilCari(
                                item = item,
                                sibuk = sibuk,
                                onTambah = { onTambahProduk(item.productId) },
                            )
                        }
                        KontrolHalamanCari(state = state, sibuk = sibuk, onCariProduk = onCariProduk)
                    }
                }
            }
        } else if (state.search.items.isNotEmpty()) {
            // Saat kotak kosong di HP, tampilkan chip barang cepat yang bisa digeser ke samping.
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                state.search.items.take(8).forEach { item ->
                    ChipBarangCepat(
                        namaBarang = item.name,
                        hargaRp = item.price,
                        aktif = !sibuk && item.price != null,
                        onKlik = { onTambahProduk(item.productId) },
                    )
                }
            }
        }
    }
}

/** Tombol cepat barang pada layar kasir tanpa memotong ukuran barang (mis. Air Mineral 600ml). */
@Composable
internal fun ChipBarangCepat(
    namaBarang: String,
    hargaRp: Long?,
    aktif: Boolean,
    onKlik: () -> Unit,
) {
    val hargaTeks = hargaRp?.let { "Rp ${formatAngkaRibuan(it)}" } ?: "-"
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(AtaColors.White)
            .border(BorderStroke(1.dp, AtaColors.Border), RoundedCornerShape(999.dp))
            .clickable(enabled = aktif, onClick = onKlik)
            .padding(horizontal = 12.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            text = namaBarang.substringBefore(" ("),
            color = AtaColors.Ink,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            softWrap = false,
        )
        Text(
            text = hargaTeks,
            color = AtaColors.AccentText,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            style = TextStyle(fontFeatureSettings = "tnum"),
            softWrap = false,
        )
    }
}

@Composable
private fun KontrolHalamanCari(
    state: FfiViewState,
    sibuk: Boolean,
    onCariProduk: (String, UInt) -> Unit,
) {
    val halamanSekarang = state.search.page
    if (halamanSekarang == 0u && !state.search.hasNext) return
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        OutlinedButton(
            onClick = {
                if (halamanSekarang > 0u) {
                    onCariProduk(state.search.query, halamanSekarang - 1u)
                }
            },
            enabled = !sibuk && halamanSekarang > 0u,
            shape = RoundedCornerShape(8.dp),
            border = BorderStroke(1.dp, AtaColors.BorderStrong),
            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
            modifier = Modifier.height(30.dp),
        ) {
            Text(text = "Prev", color = AtaColors.Ink, fontSize = 11.sp)
        }
        Text(
            text = "Hal. ${halamanSekarang + 1u}",
            color = AtaColors.Muted,
            fontSize = 11.sp,
            style = TextStyle(fontFeatureSettings = "tnum"),
        )
        OutlinedButton(
            onClick = { onCariProduk(state.search.query, halamanSekarang + 1u) },
            enabled = !sibuk && state.search.hasNext,
            shape = RoundedCornerShape(8.dp),
            border = BorderStroke(1.dp, AtaColors.BorderStrong),
            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
            modifier = Modifier.height(30.dp),
        ) {
            Text(text = "Next", color = AtaColors.Ink, fontSize = 11.sp)
        }
    }
}

@Composable
private fun PanelKeranjangDominan(
    cart: FfiCartView?,
    sibuk: Boolean,
    modePendek: Boolean = false,
    onUbahJumlah: (Long, Long, Long) -> Unit,
    onHapusBaris: (Long, Long) -> Unit,
    onTahanKeranjang: (ByteArray, Long) -> Unit,
    onBatalkanKeranjang: (ByteArray, Long) -> Unit,
    onBayar: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(18.dp),
        color = AtaColors.White,
        border = BorderStroke(1.dp, AtaColors.Border),
        shadowElevation = 0.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(if (modePendek) 10.dp else 14.dp),
            verticalArrangement = Arrangement.spacedBy(if (modePendek) 6.dp else 10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = "Keranjang",
                        color = AtaColors.Ink,
                        fontSize = if (modePendek) 14.sp else 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = (-0.2).sp,
                    )
                    if (cart != null && cart.lines.isNotEmpty()) {
                        PillStatus(
                            teks = "${cart.lines.size} item",
                            warnaBg = AtaColors.AccentSoft,
                            warnaBorder = AtaColors.AccentBorder,
                            warnaTeks = AtaColors.AccentText,
                        )
                    }
                }
                if (cart != null && cart.lines.isNotEmpty()) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedButton(
                            onClick = { onTahanKeranjang(cart.cartId, cart.revision) },
                            enabled = !sibuk,
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.Border),
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                            modifier = Modifier.height(if (modePendek) 28.dp else 30.dp),
                        ) {
                            Text(text = "Tahan", color = AtaColors.Ink, fontSize = 11.sp, fontWeight = FontWeight.Medium)
                        }
                        Surface(
                            modifier = Modifier
                                .height(if (modePendek) 28.dp else 30.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .clickable(enabled = !sibuk) {
                                    onBatalkanKeranjang(cart.cartId, cart.revision)
                                },
                            shape = RoundedCornerShape(8.dp),
                            color = AtaColors.ErrorBg,
                            border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                        ) {
                            Box(
                                modifier = Modifier.padding(horizontal = 10.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(text = "Batal", color = AtaColors.ErrorText, fontSize = 11.sp, fontWeight = FontWeight.Medium)
                            }
                        }
                    }
                }
            }

            HorizontalDivider(color = AtaColors.Border)

            if (cart == null || cart.lines.isEmpty()) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    verticalArrangement = Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        text = "Keranjang masih kosong",
                        color = AtaColors.Ink,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = "Scan barcode atau ketik nama barang di atas.",
                        color = AtaColors.Muted,
                        fontSize = 13.sp,
                    )
                }
            } else {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(if (modePendek) 6.dp else 10.dp),
                ) {
                    cart.lines.forEachIndexed { idx, line ->
                        if (idx > 0) HorizontalDivider(color = AtaColors.Border)
                        BarisKeranjang(
                            line = line,
                            revision = cart.revision,
                            sibuk = sibuk,
                            onUbahJumlah = onUbahJumlah,
                            onHapusBaris = onHapusBaris,
                        )
                    }
                }
            }

            HorizontalDivider(color = AtaColors.Border)

            // Seluruh angka dibaca langsung dari `ata-core` tanpa dihitung ulang di UI.
            if (cart != null && cart.lines.isNotEmpty() && (cart.totalDiscount > 0L || cart.tax > 0L)) {
                BarisRingkasan("Subtotal", "Rp ${formatAngkaRibuan(cart.subtotal)}")
                if (cart.totalDiscount > 0L) {
                    BarisRingkasan("Diskon", "- Rp ${formatAngkaRibuan(cart.totalDiscount)}")
                }
                if (cart.tax > 0L) {
                    BarisRingkasan("Pajak", "Rp ${formatAngkaRibuan(cart.tax)}")
                }
            }

            if (modePendek) {
                // Mode layar mendatar/pendek: gabungkan Total dan tombol Bayar dalam satu baris
                // agar ruang daftar barang di keranjang tetap lega dan terlihat utuh.
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = if (cart != null && cart.lines.isNotEmpty()) {
                                "Total · ${cart.lines.size} baris"
                            } else {
                                "Total belanja"
                            },
                            color = AtaColors.Muted,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = "Rp ${formatAngkaRibuan(cart?.total ?: 0L)}",
                            color = AtaColors.Ink,
                            fontSize = 20.sp,
                            fontWeight = FontWeight.SemiBold,
                            letterSpacing = (-0.4).sp,
                            style = TextStyle(fontFeatureSettings = "tnum"),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Button(
                        onClick = onBayar,
                        enabled = !sibuk && cart != null && cart.lines.isNotEmpty(),
                        shape = RoundedCornerShape(12.dp),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = AtaColors.Accent,
                            contentColor = AtaColors.White,
                            disabledContainerColor = AtaColors.DisabledBg,
                            disabledContentColor = AtaColors.DisabledText,
                        ),
                        elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                        contentPadding = PaddingValues(horizontal = 18.dp, vertical = 0.dp),
                        modifier = Modifier.height(44.dp),
                    ) {
                        Text(
                            text = "Bayar Sekarang",
                            fontSize = 14.sp,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                }
            } else {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.Bottom,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column {
                        Text(
                            text = "Total belanja",
                            color = AtaColors.Muted,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium,
                        )
                        if (cart != null && cart.lines.isNotEmpty()) {
                            Text(
                                text = "${cart.lines.size} baris barang",
                                color = AtaColors.SubtleText,
                                fontSize = 11.sp,
                            )
                        }
                    }
                    Text(
                        text = "Rp ${formatAngkaRibuan(cart?.total ?: 0L)}",
                        color = AtaColors.Ink,
                        fontSize = 24.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = (-0.5).sp,
                        style = TextStyle(fontFeatureSettings = "tnum"),
                    )
                }

                Button(
                    onClick = onBayar,
                    enabled = !sibuk && cart != null && cart.lines.isNotEmpty(),
                    shape = RoundedCornerShape(14.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Accent,
                        contentColor = AtaColors.White,
                        disabledContainerColor = AtaColors.DisabledBg,
                        disabledContentColor = AtaColors.DisabledText,
                    ),
                    elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(52.dp),
                ) {
                    val labelTombol = if (cart != null && cart.lines.isNotEmpty()) {
                        "Bayar Sekarang  ·  Rp ${formatAngkaRibuan(cart.total)}"
                    } else {
                        "Bayar Sekarang"
                    }
                    Text(
                        text = labelTombol,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        style = TextStyle(fontFeatureSettings = "tnum"),
                    )
                }
            }
        }
    }
}

@Composable
internal fun BarisKeranjang(
    line: FfiCartLineView,
    revision: Long,
    sibuk: Boolean,
    onUbahJumlah: (Long, Long, Long) -> Unit,
    onHapusBaris: (Long, Long) -> Unit,
) {
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = line.name,
                    color = AtaColors.Ink,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = "Rp ${formatAngkaRibuan(line.unitPrice)}",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                    style = TextStyle(fontFeatureSettings = "tnum"),
                )
            }
            Text(
                text = "Rp ${formatAngkaRibuan(line.lineTotal)}",
                color = AtaColors.Ink,
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold,
                style = TextStyle(fontFeatureSettings = "tnum"),
            )
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            // Stepper jumlah lembut (- 1 +).
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(AtaColors.SurfaceSubtle)
                    .padding(3.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(30.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(AtaColors.White)
                        .clickable(enabled = !sibuk) {
                            val baru = uniffi.ata_ffi.ubahQtyStepperMilliFfi(line.qtyMilli, false)
                            if (baru != null) {
                                onUbahJumlah(line.lineNo, baru, revision)
                            } else {
                                onHapusBaris(line.lineNo, revision)
                            }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(text = "−", color = AtaColors.Ink, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                }
                Text(
                    text = formatQtyMilli(line.qtyMilli),
                    color = AtaColors.Ink,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    style = TextStyle(fontFeatureSettings = "tnum"),
                    modifier = Modifier.padding(horizontal = 6.dp),
                )
                Box(
                    modifier = Modifier
                        .size(30.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(AtaColors.White)
                        .clickable(enabled = !sibuk) {
                            val baru = uniffi.ata_ffi.ubahQtyStepperMilliFfi(line.qtyMilli, true)
                            if (baru != null) {
                                onUbahJumlah(line.lineNo, baru, revision)
                            }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(text = "+", color = AtaColors.Ink, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                }
            }

            OutlinedButton(
                onClick = { onHapusBaris(line.lineNo, revision) },
                enabled = !sibuk,
                shape = RoundedCornerShape(8.dp),
                border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                modifier = Modifier.height(30.dp),
            ) {
                Text(text = "Hapus", color = AtaColors.ErrorText, fontSize = 11.sp)
            }
        }
    }
}

@Composable
private fun BagianKeranjangDitahan(
    heldCarts: List<FfiHeldCartSummary>,
    sibuk: Boolean,
    onLanjutkan: (ByteArray, Long) -> Unit,
    onBatalkan: (ByteArray, Long) -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(14.dp),
        color = AtaColors.SurfaceSubtle,
        border = BorderStroke(1.dp, AtaColors.Border),
    ) {
        Column(
            modifier = Modifier.padding(10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            LabelBagian("DITAHAN (${heldCarts.size})")
            heldCarts.forEachIndexed { idx, held ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "#${idx + 1} · ${held.lineCount} item · Rp ${formatAngkaRibuan(held.total)}",
                        color = AtaColors.Ink,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        style = TextStyle(fontFeatureSettings = "tnum"),
                        modifier = Modifier.weight(1f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Button(
                            onClick = { onLanjutkan(held.cartId, held.revision) },
                            enabled = !sibuk,
                            shape = RoundedCornerShape(8.dp),
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = AtaColors.Accent,
                                contentColor = AtaColors.White,
                            ),
                            elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                            modifier = Modifier.height(30.dp),
                        ) {
                            Text(text = "Lanjut", fontSize = 11.sp)
                        }
                        OutlinedButton(
                            onClick = { onBatalkan(held.cartId, held.revision) },
                            enabled = !sibuk,
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                            modifier = Modifier.height(30.dp),
                        ) {
                            Text(text = "Hapus", color = AtaColors.ErrorText, fontSize = 11.sp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun BarisHasilCari(
    item: FfiSearchItemView,
    sibuk: Boolean,
    onTambah: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(AtaColors.SurfaceInput)
            .border(BorderStroke(1.dp, AtaColors.Border), RoundedCornerShape(12.dp))
            .clickable(enabled = !sibuk && item.price != null, onClick = onTambah)
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = item.name,
                color = AtaColors.Ink,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
            val teksHarga = item.price?.let { "Rp ${formatAngkaRibuan(it)}" } ?: "Belum ada harga"
            Text(
                text = "${item.sku} · $teksHarga",
                color = AtaColors.Muted,
                fontSize = 11.sp,
                style = TextStyle(fontFeatureSettings = "tnum"),
            )
        }
        Spacer(modifier = Modifier.width(8.dp))
        Box(
            modifier = Modifier
                .size(30.dp)
                .clip(RoundedCornerShape(9.dp))
                .background(if (item.price != null) AtaColors.AccentSoft else AtaColors.DisabledBg),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "+",
                color = if (item.price != null) AtaColors.AccentText else AtaColors.DisabledText,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

@Composable
private fun LabelBagian(teks: String) {
    Text(
        text = teks,
        color = AtaColors.Muted,
        fontSize = 11.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = 0.8.sp,
    )
}

/**
 * Pemformatan teks jumlah barang dari perseribu kini dilakukan di `ata-ffi` (`formatQtyMilliFfi`).
 */
internal fun formatQtyMilli(qtyMilli: Long): String = uniffi.ata_ffi.formatQtyMilliFfi(qtyMilli)
