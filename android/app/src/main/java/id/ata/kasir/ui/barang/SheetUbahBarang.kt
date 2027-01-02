package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.AtaSurfaceSoft
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiBarisRiwayatHarga

/**
 * Sheet kelola barang PR 1c (UI tipis): ubah data, ubah harga cepat,
 * lihat riwayat harga append-only, dan arsipkan/aktifkan tanpa hapus.
 * Seluruh validasi, aturan izin, panjang PIN, dan pesan berasal dari `ata-core`.
 */
@Composable
internal fun SheetUbahBarang(
    barang: FfiBarangDenganSatuanView,
    riwayatHarga: List<FfiBarisRiwayatHarga>,
    panjangPinResmi: Int,
    sesiKelolaBarangAktif: Boolean,
    pesanError: String?,
    pesanSukses: String?,
    formatRupiah: (Long) -> String,
    onTutup: () -> Unit,
    onUbahBarang: (
        nama: String,
        sku: String,
        kategori: String,
        avatar: String,
        barcode: String,
        hargaJual: String,
        hargaGrosir: String,
        alasan: String,
        pin: String,
    ) -> Boolean,
    onUbahHargaCepat: (hargaBaru: String, grosirBaru: String, alasan: String, pin: String) -> Boolean,
    onAturArsip: (arsipkan: Boolean, alasan: String, pin: String) -> Boolean,
) {
    val satuanDasar = barang.units.firstOrNull { it.isBase } ?: barang.units.firstOrNull()
    var nama by remember(barang.sku) { mutableStateOf(barang.name) }
    var sku by remember(barang.sku) { mutableStateOf(barang.sku) }
    var kategori by remember(barang.sku) { mutableStateOf(barang.category) }
    var avatar by remember(barang.sku) { mutableStateOf(barang.avatarSymbol) }
    var barcode by remember(barang.sku) { mutableStateOf(satuanDasar?.barcode.orEmpty()) }
    var hargaJual by remember(barang.sku) { mutableStateOf(satuanDasar?.sellPriceRp?.toString().orEmpty()) }
    var hargaGrosir by remember(barang.sku) { mutableStateOf(satuanDasar?.wholesalePriceRp?.toString().orEmpty()) }
    var alasan by remember { mutableStateOf("") }
    var pinOwner by remember { mutableStateOf("") }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0x660F172A))
            .clickable(onClick = onTutup),
        contentAlignment = Alignment.BottomCenter,
    ) {
        Surface(
            shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .clickable(enabled = false) {}
                .testTag("sheet_ubah_barang"),
        ) {
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                ) {
                    Text(
                        text = "Kelola Barang",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Bold,
                        fontSize = 16.sp,
                        color = AtaInk,
                    )
                    Text(
                        text = "Tutup",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 13.sp,
                        color = AtaSlateMuted,
                        modifier = Modifier
                            .clickable(onClick = onTutup)
                            .padding(4.dp),
                    )
                }
                HorizontalDivider(color = AtaBorder)

                Column(
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f, fill = false)
                        .verticalScroll(rememberScrollState())
                        .padding(16.dp),
                ) {
                    KolomTeksUbah("Nama Barang", nama, { nama = it }, "input_ubah_nama")
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        Box(modifier = Modifier.weight(1f)) {
                            KolomTeksUbah("SKU", sku, { sku = it }, "input_ubah_sku")
                        }
                        Box(modifier = Modifier.weight(1f)) {
                            KolomTeksUbah("Barcode", barcode, { barcode = it }, "input_ubah_barcode")
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        Box(modifier = Modifier.weight(1f)) {
                            KolomTeksUbah("Kategori", kategori, { kategori = it }, "input_ubah_kategori")
                        }
                        Box(modifier = Modifier.weight(1f)) {
                            KolomTeksUbah("Avatar", avatar, { avatar = it }, "input_ubah_avatar")
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        Box(modifier = Modifier.weight(1f)) {
                            KolomTeksUbah("Harga Eceran (Rp)", hargaJual, { hargaJual = it }, "input_ubah_harga_jual", angka = true)
                        }
                        Box(modifier = Modifier.weight(1f)) {
                            KolomTeksUbah("Harga Grosir (Rp)", hargaGrosir, { hargaGrosir = it }, "input_ubah_harga_grosir", angka = true)
                        }
                    }
                    KolomTeksUbah("Alasan (opsional)", alasan, { alasan = it }, "input_ubah_alasan")

                    if (!sesiKelolaBarangAktif) {
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(
                                text = "PIN Owner ($panjangPinResmi digit)",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 12.sp,
                                color = AtaSlateDark,
                            )
                            BasicTextField(
                                value = pinOwner,
                                onValueChange = { pinOwner = it },
                                singleLine = true,
                                visualTransformation = PasswordVisualTransformation(),
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                                textStyle = TextStyle(fontFamily = PlusJakartaSans, fontSize = 14.sp, color = AtaInk),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .border(1.dp, AtaBorder, RoundedCornerShape(10.dp))
                                    .background(AtaSurfaceSoft, RoundedCornerShape(10.dp))
                                    .padding(10.dp)
                                    .testTag("input_pin_ubah_barang"),
                            )
                        }
                    }

                    HorizontalDivider(color = AtaBorder)
                    Text(
                        text = "Riwayat Harga",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Bold,
                        fontSize = 13.sp,
                        color = AtaInk,
                    )
                    if (riwayatHarga.isEmpty()) {
                        Text(
                            text = "Belum ada perubahan harga tercatat.",
                            fontFamily = PlusJakartaSans,
                            fontSize = 12.sp,
                            color = AtaSlateMuted,
                        )
                    } else {
                        riwayatHarga.forEach { r ->
                            Surface(
                                shape = RoundedCornerShape(8.dp),
                                color = AtaSurfaceSoft,
                                border = BorderStroke(1.dp, AtaBorder),
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Column(modifier = Modifier.padding(8.dp)) {
                                    Text(
                                        text = "${r.unitName}: ${formatRupiah(r.oldPriceRp)} → ${formatRupiah(r.newPriceRp)}",
                                        fontFamily = PlusJakartaSans,
                                        fontWeight = FontWeight.SemiBold,
                                        fontSize = 12.sp,
                                        color = AtaInk,
                                    )
                                    if (r.reason.isNotEmpty()) {
                                        Text(
                                            text = r.reason,
                                            fontFamily = PlusJakartaSans,
                                            fontSize = 11.sp,
                                            color = AtaSlateMuted,
                                        )
                                    }
                                }
                            }
                        }
                    }
                }

                HorizontalDivider(color = AtaBorder)
                Column(
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(Color.White)
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                ) {
                    if (!pesanError.isNullOrBlank()) {
                        Text(
                            text = pesanError,
                            fontFamily = PlusJakartaSans,
                            fontSize = 12.sp,
                            color = AtaRed,
                            modifier = Modifier.testTag("pesan_error_ubah_barang"),
                        )
                    }
                    if (!pesanSukses.isNullOrBlank()) {
                        Text(
                            text = pesanSukses,
                            fontFamily = PlusJakartaSans,
                            fontSize = 12.sp,
                            color = AtaEmerald,
                            modifier = Modifier.testTag("pesan_sukses_ubah_barang"),
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        Surface(
                            shape = RoundedCornerShape(10.dp),
                            color = AtaSurfaceSoft,
                            border = BorderStroke(1.dp, AtaBorder),
                            modifier = Modifier
                                .weight(1f)
                                .clickable {
                                    onUbahHargaCepat(hargaJual, hargaGrosir, alasan, pinOwner)
                                }
                                .testTag("btn_ubah_harga_cepat"),
                        ) {
                            Box(contentAlignment = Alignment.Center, modifier = Modifier.padding(vertical = 10.dp)) {
                                Text(
                                    text = "Simpan Harga",
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 12.sp,
                                    color = AtaInk,
                                )
                            }
                        }
                        Surface(
                            shape = RoundedCornerShape(10.dp),
                            color = AtaEmerald,
                            modifier = Modifier
                                .weight(1f)
                                .clickable {
                                    onUbahBarang(nama, sku, kategori, avatar, barcode, hargaJual, hargaGrosir, alasan, pinOwner)
                                }
                                .testTag("btn_simpan_ubah_barang"),
                        ) {
                            Box(contentAlignment = Alignment.Center, modifier = Modifier.padding(vertical = 10.dp)) {
                                Text(
                                    text = "Simpan Perubahan",
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = FontWeight.Bold,
                                    fontSize = 12.sp,
                                    color = Color.White,
                                )
                            }
                        }
                    }
                    Surface(
                        shape = RoundedCornerShape(10.dp),
                        color = Color(0xFFFEF2F2),
                        border = BorderStroke(1.dp, Color(0xFFFECACA)),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                onAturArsip(true, alasan, pinOwner)
                            }
                            .testTag("btn_arsipkan_barang"),
                    ) {
                        Box(contentAlignment = Alignment.Center, modifier = Modifier.padding(vertical = 8.dp)) {
                            Text(
                                text = "Arsipkan Barang (tanpa hapus)",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 12.sp,
                                color = AtaRed,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun KolomTeksUbah(
    label: String,
    nilai: String,
    onUbah: (String) -> Unit,
    tag: String,
    angka: Boolean = false,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = label,
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.SemiBold,
            fontSize = 12.sp,
            color = AtaSlateDark,
        )
        BasicTextField(
            value = nilai,
            onValueChange = onUbah,
            singleLine = true,
            keyboardOptions = if (angka) {
                KeyboardOptions(keyboardType = KeyboardType.Number)
            } else {
                KeyboardOptions.Default
            },
            textStyle = TextStyle(fontFamily = PlusJakartaSans, fontSize = 14.sp, color = AtaInk),
            modifier = Modifier
                .fillMaxWidth()
                .border(1.dp, AtaBorder, RoundedCornerShape(10.dp))
                .background(AtaSurfaceSoft, RoundedCornerShape(10.dp))
                .padding(10.dp)
                .testTag(tag),
        )
    }
}
