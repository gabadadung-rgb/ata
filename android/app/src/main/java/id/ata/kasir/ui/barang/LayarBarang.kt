package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.komponen.FooterTerenkripsi
import id.ata.kasir.ui.komponen.LogoAta
import id.ata.kasir.ui.komponen.NavigasiBawahAta
import id.ata.kasir.ui.komponen.TitikStatusKoneksi
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateHint
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.AtaSurfaceSoft
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiViewState

/**
 * Layar Kelola Barang (khusus Pemilik), responsif potrait dan lanskap.
 *
 * UI tipis: seluruh daftar satuan, pencarian, validasi, SKU otomatis, peringatan dobel,
 * izin Owner, PIN, pesan sukses, dan enkripsi `harga_beli` write-only berasal dari `ata-core`.
 */
@Composable
fun LayarBarang(
    viewState: FfiViewState,
    daftarBarang: List<FfiBarangDenganSatuanView>,
    daftarSatuan: List<String>,
    sesiKelolaBarangAktif: Boolean,
    peringatanNamaSama: String?,
    dataTerenkripsi: Boolean,
    modeLatihanAktif: Boolean,
    pesanError: String?,
    pesanSukses: String?,
    formatRupiah: (Long) -> String,
    formatDigitRupiah: (String) -> String,
    onCariBarang: (String) -> Unit,
    onSimpanBarang: (
        nama: String,
        hargaJualDigit: String,
        hargaBeliDigit: String,
        satuan: String,
        barcode: String,
        skuOpsional: String,
        pin: String,
        konfirmasiNamaSama: Boolean,
    ) -> Boolean,
    onHapusPesan: () -> Unit,
    onPilihLayar: (FfiScreen) -> Unit,
) {
    var kueriCari by remember { mutableStateOf("") }
    var tampilSheetTambah by remember { mutableStateOf(false) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.White)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .testTag("layar_barang"),
    ) {
        Column(modifier = Modifier.fillMaxSize()) {
            // Header ringkas sesuai acuan HTML (tanpa tombol ganti peran)
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
                modifier = Modifier
                    .fillMaxWidth()
                    .height(54.dp)
                    .padding(horizontal = 16.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    LogoAta(ukuranIkon = 26.dp, ukuranTeks = 22.sp)
                    if (modeLatihanAktif) {
                        Spacer(modifier = Modifier.width(8.dp))
                        Text(
                            text = "LATIHAN",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp,
                            color = AtaAmberText,
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(AtaAmberBg)
                                .border(1.dp, AtaAmberBorder, RoundedCornerShape(999.dp))
                                .padding(horizontal = 8.dp, vertical = 2.dp),
                        )
                    }
                }
                TitikStatusKoneksi(terhubung = viewState.sync.connected)
            }
            HorizontalDivider(thickness = 1.dp, color = AtaBorder)

            // Judul + CTA Tambah + Kolom Cari
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(Color.White)
                    .padding(horizontal = 16.dp, vertical = 12.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Kelola Barang",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Bold,
                            fontSize = 17.sp,
                            color = AtaSlateDark,
                        )
                        Text(
                            text = "Katalog aktif · Harga beli write-only",
                            fontFamily = PlusJakartaSans,
                            fontSize = 11.sp,
                            color = AtaSlateMuted,
                        )
                    }
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = AtaSlateDark,
                        modifier = Modifier
                            .clip(RoundedCornerShape(12.dp))
                            .clickable {
                                onHapusPesan()
                                tampilSheetTambah = true
                            }
                            .testTag("btn_tambah_barang"),
                    ) {
                        Text(
                            text = "+ Tambah",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.5.sp,
                            color = Color.White,
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 9.dp),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))

                KotakInputSederhana(
                    nilai = kueriCari,
                    placeholder = "Cari barang / SKU...",
                    onNilaiBerubah = {
                        kueriCari = it
                        onCariBarang(it)
                    },
                    modifier = Modifier.testTag("input_cari_barang"),
                )

                if (!pesanSukses.isNullOrEmpty()) {
                    Spacer(modifier = Modifier.height(8.dp))
                    Text(
                        text = pesanSukses,
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.sp,
                        color = AtaEmerald,
                        modifier = Modifier.testTag("pesan_sukses_barang"),
                    )
                }
            }

            // Daftar barang responsif (1 kolom potrait, 2 kolom lanskap)
            BoxWithConstraints(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .background(AtaSurfaceSoft),
            ) {
                val kolom = if (maxWidth > maxHeight && maxWidth >= 560.dp) 2 else 1
                if (daftarBarang.isEmpty()) {
                    Box(
                        contentAlignment = Alignment.Center,
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(24.dp),
                    ) {
                        Surface(
                            shape = RoundedCornerShape(16.dp),
                            color = Color.White,
                            border = BorderStroke(1.dp, AtaBorder),
                        ) {
                            Text(
                                text = "Belum ada barang di katalog.",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 13.5.sp,
                                color = AtaSlateDark,
                                modifier = Modifier.padding(horizontal = 24.dp, vertical = 20.dp),
                            )
                        }
                    }
                } else {
                    LazyVerticalGrid(
                        columns = GridCells.Fixed(kolom),
                        contentPadding = PaddingValues(16.dp),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(daftarBarang, key = { it.sku }) { barang ->
                            KartuBarang(barang = barang, formatRupiah = formatRupiah)
                        }
                    }
                }
            }

            NavigasiBawahAta(
                layarAktif = FfiScreen.BARANG,
                bolehKelolaBarang = viewState.cashier?.bolehKelolaBarang == true,
                onPilihLayar = onPilihLayar,
            )
            FooterTerenkripsi(
                dataTerenkripsi = dataTerenkripsi,
                modifier = Modifier.padding(bottom = 6.dp),
            )
        }

        if (tampilSheetTambah) {
            SheetTambahBarang(
                daftarSatuan = daftarSatuan,
                sesiKelolaBarangAktif = sesiKelolaBarangAktif,
                peringatanNamaSama = peringatanNamaSama,
                pesanError = pesanError,
                pesanSukses = pesanSukses,
                formatDigitRupiah = formatDigitRupiah,
                onTutup = {
                    onHapusPesan()
                    tampilSheetTambah = false
                },
                onSimpan = { nama, hargaJual, hargaBeli, satuan, barcode, skuOpsional, pin, konfirmasiNamaSama, tambahLagi ->
                    val ok = onSimpanBarang(
                        nama,
                        hargaJual,
                        hargaBeli,
                        satuan,
                        barcode,
                        skuOpsional,
                        pin,
                        konfirmasiNamaSama,
                    )
                    if (ok && !tambahLagi) {
                        tampilSheetTambah = false
                    }
                    ok
                },
                onBatalKonfirmasi = onHapusPesan,
            )
        }
    }
}

@Composable
private fun KartuBarang(
    barang: FfiBarangDenganSatuanView,
    formatRupiah: (Long) -> String,
) {
    val satuanUtama = barang.units.firstOrNull { it.isBase } ?: barang.units.firstOrNull()
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = Color.White,
        border = BorderStroke(1.dp, AtaBorder),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 12.dp),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = barang.name,
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 13.5.sp,
                    color = AtaInk,
                )
                Spacer(modifier = Modifier.height(2.dp))
                Text(
                    text = "${barang.sku} · /${satuanUtama?.unitName ?: "-"}",
                    fontFamily = PlusJakartaSans,
                    fontSize = 11.sp,
                    color = AtaSlateHint,
                )
                Spacer(modifier = Modifier.height(2.dp))
                Text(
                    text = "Harga beli terenkripsi di server (write-only)",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.SemiBold,
                    fontSize = 10.5.sp,
                    color = AtaEmerald,
                )
            }
            Spacer(modifier = Modifier.width(8.dp))
            Text(
                text = "Rp ${formatRupiah(satuanUtama?.hargaJualTampilRp ?: 0L)}",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.ExtraBold,
                fontSize = 14.sp,
                color = AtaSlateDark,
            )
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SheetTambahBarang(
    daftarSatuan: List<String>,
    sesiKelolaBarangAktif: Boolean,
    peringatanNamaSama: String?,
    pesanError: String?,
    pesanSukses: String?,
    formatDigitRupiah: (String) -> String,
    onTutup: () -> Unit,
    onBatalKonfirmasi: () -> Unit,
    onSimpan: (
        nama: String,
        hargaJualDigit: String,
        hargaBeliDigit: String,
        satuan: String,
        barcode: String,
        skuOpsional: String,
        pin: String,
        konfirmasiNamaSama: Boolean,
        tambahLagi: Boolean,
    ) -> Boolean,
) {
    var nama by remember { mutableStateOf("") }
    var barcode by remember { mutableStateOf("") }
    var skuOpsional by remember { mutableStateOf("") }
    var hargaJualDigit by remember { mutableStateOf("") }
    var hargaBeliDigit by remember { mutableStateOf("") }
    var satuanTerpilih by remember(daftarSatuan) {
        mutableStateOf(daftarSatuan.firstOrNull().orEmpty())
    }
    var pinOwner by remember { mutableStateOf("") }
    var modeTambahLagiTerakhir by remember { mutableStateOf(false) }

    val bersihkanForm = {
        nama = ""
        barcode = ""
        skuOpsional = ""
        hargaJualDigit = ""
        hargaBeliDigit = ""
        pinOwner = ""
    }

    Box(
        contentAlignment = Alignment.BottomCenter,
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0x660F172A))
            .clickable(onClick = onTutup),
    ) {
        Surface(
            shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .clickable(enabled = false, onClick = {})
                .testTag("sheet_tambah_barang"),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 18.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        text = "Tambah Barang",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Bold,
                        fontSize = 16.sp,
                        color = AtaSlateDark,
                    )
                    Text(
                        text = "Tutup",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.5.sp,
                        color = AtaSlateMuted,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .clickable(onClick = onTutup)
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }

                if (!pesanSukses.isNullOrEmpty()) {
                    Spacer(modifier = Modifier.height(8.dp))
                    Text(
                        text = pesanSukses,
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.sp,
                        color = AtaEmerald,
                        modifier = Modifier.testTag("pesan_sukses_sheet_barang"),
                    )
                }

                Spacer(modifier = Modifier.height(12.dp))
                LabelInput("Nama Barang")
                KotakInputSederhana(
                    nilai = nama,
                    placeholder = "Contoh: Indomie Goreng",
                    onNilaiBerubah = { nama = it },
                    modifier = Modifier.testTag("input_nama_barang"),
                )

                Spacer(modifier = Modifier.height(10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Column(modifier = Modifier.weight(1f)) {
                        LabelInput("Barcode (opsional)")
                        KotakInputSederhana(
                            nilai = barcode,
                            placeholder = "Ketik barcode",
                            onNilaiBerubah = { barcode = it },
                            modifier = Modifier.testTag("input_barcode_barang"),
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        LabelInput("SKU (otomatis jika kosong)")
                        KotakInputSederhana(
                            nilai = skuOpsional,
                            placeholder = "Otomatis",
                            onNilaiBerubah = { skuOpsional = it },
                            modifier = Modifier.testTag("input_sku_barang"),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Column(modifier = Modifier.weight(1f)) {
                        LabelInput("Harga Jual (Rp)")
                        KotakInputSederhana(
                            nilai = formatDigitRupiah(hargaJualDigit),
                            placeholder = "0",
                            keyboardType = KeyboardType.Number,
                            onNilaiBerubah = { baru -> hargaJualDigit = baru.filter { it.isDigit() } },
                            modifier = Modifier.testTag("input_harga_jual"),
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        LabelInput("Harga Beli (write-only)")
                        KotakInputSederhana(
                            nilai = formatDigitRupiah(hargaBeliDigit),
                            placeholder = "Opsional",
                            keyboardType = KeyboardType.Number,
                            onNilaiBerubah = { baru -> hargaBeliDigit = baru.filter { it.isDigit() } },
                            modifier = Modifier.testTag("input_modal_barang_wo"),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))
                LabelInput("Satuan")
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    daftarSatuan.forEach { opsi ->
                        val aktif = opsi == satuanTerpilih
                        Text(
                            text = opsi,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 11.5.sp,
                            color = if (aktif) Color.White else AtaSlateDark,
                            modifier = Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (aktif) AtaSlateDark else Color.White)
                                .border(
                                    1.dp,
                                    if (aktif) AtaSlateDark else AtaBorder,
                                    RoundedCornerShape(8.dp),
                                )
                                .clickable { satuanTerpilih = opsi }
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))
                if (sesiKelolaBarangAktif) {
                    Text(
                        text = "Sesi kelola barang terbuka (terkunci otomatis bila 5 menit diam / keluar menu / ke latar).",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Medium,
                        fontSize = 11.5.sp,
                        color = AtaEmerald,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(Color(0xFFECFDF5))
                            .border(1.dp, Color(0xFFA7F3D0), RoundedCornerShape(10.dp))
                            .padding(horizontal = 10.dp, vertical = 8.dp)
                            .testTag("status_sesi_barang_aktif"),
                    )
                } else {
                    LabelInput("PIN Pemilik (6 digit)")
                    KotakInputSederhana(
                        nilai = pinOwner,
                        placeholder = "Masukkan PIN untuk membuka sesi",
                        keyboardType = KeyboardType.NumberPassword,
                        rahasia = true,
                        onNilaiBerubah = { baru -> pinOwner = baru.filter { it.isDigit() } },
                        modifier = Modifier.testTag("input_pin_simpan_barang"),
                    )
                }

                if (!peringatanNamaSama.isNullOrEmpty()) {
                    Spacer(modifier = Modifier.height(10.dp))
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(AtaAmberBg)
                            .border(1.dp, AtaAmberBorder, RoundedCornerShape(12.dp))
                            .padding(12.dp)
                            .testTag("banner_nama_sama"),
                    ) {
                        Text(
                            text = peringatanNamaSama,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.sp,
                            color = AtaAmberText,
                        )
                        Spacer(modifier = Modifier.height(8.dp))
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Surface(
                                shape = RoundedCornerShape(10.dp),
                                color = Color.White,
                                border = BorderStroke(1.dp, AtaAmberBorder),
                                modifier = Modifier
                                    .weight(1f)
                                    .height(38.dp)
                                    .clip(RoundedCornerShape(10.dp))
                                    .clickable(onClick = onBatalKonfirmasi),
                            ) {
                                Box(contentAlignment = Alignment.Center) {
                                    Text(
                                        text = "Batal",
                                        fontFamily = PlusJakartaSans,
                                        fontWeight = FontWeight.SemiBold,
                                        fontSize = 12.5.sp,
                                        color = AtaAmberText,
                                    )
                                }
                            }
                            Surface(
                                shape = RoundedCornerShape(10.dp),
                                color = AtaSlateDark,
                                modifier = Modifier
                                    .weight(1f)
                                    .height(38.dp)
                                    .clip(RoundedCornerShape(10.dp))
                                    .clickable {
                                        val ok = onSimpan(
                                            nama,
                                            hargaJualDigit,
                                            hargaBeliDigit,
                                            satuanTerpilih,
                                            barcode,
                                            skuOpsional,
                                            pinOwner,
                                            true,
                                            modeTambahLagiTerakhir,
                                        )
                                        if (ok && modeTambahLagiTerakhir) {
                                            bersihkanForm()
                                        }
                                    }
                                    .testTag("btn_tetap_simpan_nama_sama"),
                            ) {
                                Box(contentAlignment = Alignment.Center) {
                                    Text(
                                        text = "Tetap Simpan",
                                        fontFamily = PlusJakartaSans,
                                        fontWeight = FontWeight.SemiBold,
                                        fontSize = 12.5.sp,
                                        color = Color.White,
                                    )
                                }
                            }
                        }
                    }
                }

                if (!pesanError.isNullOrEmpty()) {
                    Spacer(modifier = Modifier.height(8.dp))
                    Text(
                        text = pesanError,
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.sp,
                        color = AtaRed,
                        modifier = Modifier.testTag("pesan_error_barang"),
                    )
                }

                Spacer(modifier = Modifier.height(14.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = Color.White,
                        border = BorderStroke(1.dp, AtaSlateDark),
                        modifier = Modifier
                            .weight(1f)
                            .height(46.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .clickable {
                                modeTambahLagiTerakhir = true
                                val ok = onSimpan(
                                    nama,
                                    hargaJualDigit,
                                    hargaBeliDigit,
                                    satuanTerpilih,
                                    barcode,
                                    skuOpsional,
                                    pinOwner,
                                    false,
                                    true,
                                )
                                if (ok) {
                                    bersihkanForm()
                                } else {
                                    pinOwner = ""
                                }
                            }
                            .testTag("btn_simpan_dan_tambah_lagi"),
                    ) {
                        Box(contentAlignment = Alignment.Center) {
                            Text(
                                text = "Simpan & Tambah Lagi",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 12.5.sp,
                                color = AtaSlateDark,
                            )
                        }
                    }
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = AtaSlateDark,
                        modifier = Modifier
                            .weight(1f)
                            .height(46.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .clickable {
                                modeTambahLagiTerakhir = false
                                val ok = onSimpan(
                                    nama,
                                    hargaJualDigit,
                                    hargaBeliDigit,
                                    satuanTerpilih,
                                    barcode,
                                    skuOpsional,
                                    pinOwner,
                                    false,
                                    false,
                                )
                                if (!ok) {
                                    pinOwner = ""
                                }
                            }
                            .testTag("btn_simpan_barang"),
                    ) {
                        Box(contentAlignment = Alignment.Center) {
                            Text(
                                text = "Simpan Barang",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 13.5.sp,
                                color = Color.White,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun LabelInput(teks: String) {
    Text(
        text = teks,
        fontFamily = PlusJakartaSans,
        fontWeight = FontWeight.SemiBold,
        fontSize = 12.sp,
        color = AtaSlateMuted,
        modifier = Modifier.padding(bottom = 4.dp),
    )
}

@Composable
private fun KotakInputSederhana(
    nilai: String,
    placeholder: String,
    onNilaiBerubah: (String) -> Unit,
    modifier: Modifier = Modifier,
    keyboardType: KeyboardType = KeyboardType.Text,
    rahasia: Boolean = false,
) {
    Box(
        contentAlignment = Alignment.CenterStart,
        modifier = Modifier
            .fillMaxWidth()
            .height(42.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(AtaSurfaceSoft)
            .border(1.dp, AtaBorder, RoundedCornerShape(12.dp))
            .padding(horizontal = 12.dp),
    ) {
        if (nilai.isEmpty()) {
            Text(
                text = placeholder,
                fontFamily = PlusJakartaSans,
                fontSize = 13.sp,
                color = AtaSlateHint,
            )
        }
        BasicTextField(
            value = nilai,
            onValueChange = onNilaiBerubah,
            singleLine = true,
            textStyle = TextStyle(
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.Medium,
                fontSize = 13.5.sp,
                color = AtaInk,
            ),
            keyboardOptions = KeyboardOptions(keyboardType = keyboardType),
            visualTransformation = if (rahasia) {
                PasswordVisualTransformation()
            } else {
                androidx.compose.ui.text.input.VisualTransformation.None
            },
            modifier = modifier.fillMaxWidth(),
        )
    }
}
