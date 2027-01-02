package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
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
import androidx.compose.material3.Switch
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
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.SatuanTambahanUi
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

/**
 * Sheet tambah barang `PR 1b` (UI tipis):
 * seluruh pilihan satuan/kategori/avatar, validasi, konversi pecahan,
 * deteksi duplikat, sesi PIN 5 menit, dan petunjuk berasal dari `ata-core`.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SheetTambahBarang(
    daftarSatuan: List<String>,
    daftarKategori: List<String>,
    daftarAvatar: List<String>,
    labelSatuanLainnya: String,
    petunjukSesiPin: String,
    sesiKelolaBarangAktif: Boolean,
    peringatanNamaSama: String?,
    pesanError: String?,
    pesanSukses: String?,
    formatDigitRupiah: (String) -> String,
    onTutup: () -> Unit,
    onBatalKonfirmasi: () -> Unit,
    onSimpan: (
        nama: String,
        kategori: String,
        avatarSimbol: String,
        hargaJualDigit: String,
        hargaGrosirDigit: String,
        hargaBeliDigit: String,
        satuan: String,
        barcode: String,
        skuOpsional: String,
        bolehPecahanDasar: Boolean,
        satuanTambahan: List<SatuanTambahanUi>,
        pin: String,
        konfirmasiNamaSama: Boolean,
        tambahLagi: Boolean,
    ) -> Boolean,
    tabAwal: Int = 0,
    daftarPaketSembako: List<uniffi.ata_ffi.FfiItemPaketSembako> = emptyList(),
    templateCsvV10: String = "",
    barisPratinjauCsv: List<uniffi.ata_ffi.FfiBarisPratinjauCsvV10> = emptyList(),
    formatRupiah: (Long) -> String = { it.toString() },
    onHitungExpiredBulan: (Int) -> String = { "" },
    onPilihCsvPratinjau: (String) -> Unit = {},
    onKonfirmasiImporCsv: (String, List<UInt>, String) -> Boolean = { _, _, _ -> false },
    onBatalPratinjauCsv: () -> Unit = {},
    onCekBarcodeForm: (String, (String) -> Unit) -> Unit = { _, _ -> },
) {
    var tabAktif by remember(tabAwal) { mutableStateOf(tabAwal) }
    var expiredAwal by remember { mutableStateOf("") }
    var tampilScanForm by remember { mutableStateOf(false) }
    var statusScanForm by remember { mutableStateOf<String?>(null) }
    var nama by remember { mutableStateOf("") }
    var kategori by remember(daftarKategori) { mutableStateOf(daftarKategori.firstOrNull().orEmpty()) }
    var avatarSimbol by remember(daftarAvatar) { mutableStateOf(daftarAvatar.firstOrNull().orEmpty()) }
    var barcode by remember { mutableStateOf("") }
    var skuOpsional by remember { mutableStateOf("") }
    var hargaJualDigit by remember { mutableStateOf("") }
    var hargaGrosirDigit by remember { mutableStateOf("") }
    var hargaBeliDigit by remember { mutableStateOf("") }
    var satuanPilihan by remember(daftarSatuan) { mutableStateOf(daftarSatuan.firstOrNull().orEmpty()) }
    var satuanLainnyaTeks by remember { mutableStateOf("") }
    var bolehPecahanDasar by remember { mutableStateOf(false) }
    var satuanTambahan by remember { mutableStateOf<List<SatuanTambahanUi>>(emptyList()) }
    var pinOwner by remember { mutableStateOf("") }
    var modeTambahLagiTerakhir by remember { mutableStateOf(false) }

    val satuanEfektif = if (labelSatuanLainnya.isNotEmpty() && satuanPilihan == labelSatuanLainnya) {
        satuanLainnyaTeks
    } else {
        satuanPilihan
    }

    val bersihkanForm = {
        nama = ""
        barcode = ""
        skuOpsional = ""
        hargaJualDigit = ""
        hargaGrosirDigit = ""
        hargaBeliDigit = ""
        satuanLainnyaTeks = ""
        bolehPecahanDasar = false
        satuanTambahan = emptyList()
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
            Column(modifier = Modifier.fillMaxWidth()) {
                // Header tetap
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 20.dp, vertical = 14.dp),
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
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 20.dp)
                        .padding(bottom = 10.dp)
                        .background(Color(0xFFF1F5F9), RoundedCornerShape(10.dp))
                        .padding(4.dp),
                ) {
                    listOf("Manual" to "tab_tambah_manual", "Paket Sembako" to "tab_tambah_paket", "Impor CSV" to "tab_tambah_csv")
                        .forEachIndexed { idx, (label, tag) ->
                            val aktif = tabAktif == idx
                            Surface(
                                shape = RoundedCornerShape(8.dp),
                                color = if (aktif) Color.White else Color.Transparent,
                                shadowElevation = if (aktif) 1.dp else 0.dp,
                                modifier = Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(8.dp))
                                    .clickable { tabAktif = idx }
                                    .testTag(tag),
                            ) {
                                Text(
                                    text = label,
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = if (aktif) FontWeight.Bold else FontWeight.Medium,
                                    fontSize = 11.sp,
                                    color = if (aktif) AtaSlateDark else AtaSlateMuted,
                                    maxLines = 1,
                                    modifier = Modifier.padding(vertical = 6.dp, horizontal = 4.dp),
                                )
                            }
                        }
                }
                HorizontalDivider(thickness = 1.dp, color = AtaBorder)

                // Area form yang dapat digulir sampai kolom terakhir
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f, fill = false)
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 20.dp, vertical = 12.dp),
                ) {
                if (tabAktif == 1) {
                    TabPaketSembakoV10(
                        daftarPaket = daftarPaketSembako,
                        pinSesiAktif = sesiKelolaBarangAktif,
                        pinMasukan = pinOwner,
                        onSimpanTerpilih = { terpilih ->
                            terpilih.forEach { (item, hJual) ->
                                onSimpan(
                                    item.nama,
                                    item.kategori,
                                    item.avatarSimbol,
                                    hJual,
                                    "",
                                    "",
                                    item.satuanDasar,
                                    "",
                                    "",
                                    false,
                                    emptyList(),
                                    pinOwner,
                                    true,
                                    true,
                                )
                            }
                        },
                    )
                    Spacer(modifier = Modifier.height(10.dp))
                } else if (tabAktif == 2) {
                    TabImporCsvV10(
                        templateCsv = templateCsvV10,
                        barisPratinjau = barisPratinjauCsv,
                        formatRupiah = formatRupiah,
                        onPilihCsvMentah = onPilihCsvPratinjau,
                        onKonfirmasiImpor = { isi, pilih ->
                            onKonfirmasiImporCsv(isi, pilih, pinOwner)
                        },
                        onBatalPratinjau = onBatalPratinjauCsv,
                    )
                    Spacer(modifier = Modifier.height(10.dp))
                }
                if (tabAktif == 0) {

                Spacer(modifier = Modifier.height(10.dp))
                LabelInput("Avatar / Simbol")
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    daftarAvatar.forEach { av ->
                        val aktif = av == avatarSimbol
                        Text(
                            text = av,
                            fontSize = 18.sp,
                            modifier = Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (aktif) Color(0xFFE2E8F0) else AtaSurfaceSoft)
                                .border(1.dp, if (aktif) AtaSlateDark else AtaBorder, RoundedCornerShape(8.dp))
                                .clickable { avatarSimbol = av }
                                .padding(horizontal = 8.dp, vertical = 4.dp),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))
                LabelInput("Nama Barang")
                KotakInputSederhana(
                    nilai = nama,
                    placeholder = "Contoh: Indomie Goreng",
                    onNilaiBerubah = { nama = it },
                    modifier = Modifier.testTag("input_nama_barang"),
                )

                Spacer(modifier = Modifier.height(10.dp))
                LabelInput("Kategori")
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    daftarKategori.forEach { kat ->
                        val aktif = kat == kategori
                        ChipOpsi(label = kat, aktif = aktif, onClick = { kategori = kat })
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.Bottom,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Row(
                            horizontalArrangement = Arrangement.SpaceBetween,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            LabelInput("Barcode (opsional)")
                            Text(
                                text = "Auto-lanjut ke Nama",
                                fontFamily = PlusJakartaSans,
                                fontSize = 10.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = AtaEmerald,
                            )
                        }
                        KotakInputSederhana(
                            nilai = barcode,
                            placeholder = "Tembak scanner / ketik",
                            onNilaiBerubah = { barcode = it },
                            modifier = Modifier.testTag("input_barcode_barang"),
                        )
                    }
                    Surface(
                        shape = RoundedCornerShape(10.dp),
                        color = Color(0xFFECFDF5),
                        border = BorderStroke(1.dp, Color(0xFFA7F3D0)),
                        modifier = Modifier
                            .clip(RoundedCornerShape(10.dp))
                            .clickable { tampilScanForm = true }
                            .testTag("btn_kamera_barcode_form"),
                    ) {
                        Text(
                            text = "Kamera",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.sp,
                            color = Color(0xFF065F46),
                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                        )
                    }
                }
                Spacer(modifier = Modifier.height(8.dp))
                LabelInput("SKU (otomatis jika kosong)")
                KotakInputSederhana(
                    nilai = skuOpsional,
                    placeholder = "Otomatis",
                    onNilaiBerubah = { skuOpsional = it },
                    modifier = Modifier.testTag("input_sku_barang"),
                )

                Spacer(modifier = Modifier.height(10.dp))
                LabelInput("Satuan Dasar")
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    daftarSatuan.forEach { opsi ->
                        ChipOpsi(label = opsi, aktif = opsi == satuanPilihan, onClick = { satuanPilihan = opsi })
                    }
                    if (labelSatuanLainnya.isNotEmpty()) {
                        ChipOpsi(
                            label = labelSatuanLainnya,
                            aktif = satuanPilihan == labelSatuanLainnya,
                            onClick = { satuanPilihan = labelSatuanLainnya },
                        )
                    }
                }
                if (labelSatuanLainnya.isNotEmpty() && satuanPilihan == labelSatuanLainnya) {
                    Spacer(modifier = Modifier.height(6.dp))
                    KotakInputSederhana(
                        nilai = satuanLainnyaTeks,
                        placeholder = "Ketik nama satuan bebas",
                        onNilaiBerubah = { satuanLainnyaTeks = it },
                        modifier = Modifier.testTag("input_satuan_lainnya"),
                    )
                }

                Spacer(modifier = Modifier.height(8.dp))
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        text = "Timbang (pecahan) & jual per nominal",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Medium,
                        fontSize = 12.sp,
                        color = AtaSlateDark,
                        modifier = Modifier.weight(1f),
                    )
                    Switch(
                        checked = bolehPecahanDasar,
                        onCheckedChange = { bolehPecahanDasar = it },
                        modifier = Modifier.testTag("switch_pecahan_dasar"),
                    )
                }

                Spacer(modifier = Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Column(modifier = Modifier.weight(1f)) {
                        LabelInput("Harga Eceran (Rp)")
                        KotakInputSederhana(
                            nilai = formatDigitRupiah(hargaJualDigit),
                            placeholder = "0",
                            keyboardType = KeyboardType.Number,
                            onNilaiBerubah = { baru -> hargaJualDigit = baru.filter { it.isDigit() } },
                            modifier = Modifier.testTag("input_harga_jual"),
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        LabelInput("Harga Grosir (opsional)")
                        KotakInputSederhana(
                            nilai = formatDigitRupiah(hargaGrosirDigit),
                            placeholder = "Opsional",
                            keyboardType = KeyboardType.Number,
                            onNilaiBerubah = { baru -> hargaGrosirDigit = baru.filter { it.isDigit() } },
                            modifier = Modifier.testTag("input_harga_grosir"),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(8.dp))
                LabelInput("Harga Beli (write-only)")
                KotakInputSederhana(
                    nilai = formatDigitRupiah(hargaBeliDigit),
                    placeholder = "Opsional (terenkripsi, tidak dibaca balik)",
                    keyboardType = KeyboardType.Number,
                    onNilaiBerubah = { baru -> hargaBeliDigit = baru.filter { it.isDigit() } },
                    modifier = Modifier.testTag("input_modal_barang_wo"),
                )

                Spacer(modifier = Modifier.height(10.dp))
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    LabelInput("Satuan Bertingkat (opsional)")
                    Text(
                        text = "+ Tambah Satuan",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.sp,
                        color = AtaSlateDark,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .border(1.dp, AtaBorder, RoundedCornerShape(8.dp))
                            .clickable {
                                satuanTambahan = satuanTambahan.toMutableList().apply {
                                    add(SatuanTambahanUi())
                                }
                            }
                            .padding(horizontal = 10.dp, vertical = 4.dp)
                            .testTag("btn_tambah_satuan_tingkat"),
                    )
                }

                satuanTambahan.forEachIndexed { idx, item ->
                    Spacer(modifier = Modifier.height(6.dp))
                    KartuSatuanTambahanInput(
                        indeks = idx,
                        item = item,
                        formatDigitRupiah = formatDigitRupiah,
                        onUbah = { baru ->
                            satuanTambahan = satuanTambahan.toMutableList().also { it[idx] = baru }
                        },
                        onHapus = {
                            satuanTambahan = satuanTambahan.toMutableList().also { it.removeAt(idx) }
                        },
                    )
                }

                Spacer(modifier = Modifier.height(10.dp))
                if (sesiKelolaBarangAktif) {
                    Text(
                        text = petunjukSesiPin,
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
                    if (petunjukSesiPin.isNotEmpty()) {
                        Spacer(modifier = Modifier.height(4.dp))
                        Text(
                            text = petunjukSesiPin,
                            fontFamily = PlusJakartaSans,
                            fontSize = 11.sp,
                            color = AtaSlateMuted,
                            modifier = Modifier.testTag("petunjuk_sesi_pin"),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))
                BagianExpiredAwalV10(
                    nilaiExpired = expiredAwal,
                    onNilaiBerubah = { expiredAwal = it },
                    onTambahBulan = { bln ->
                        expiredAwal = onHitungExpiredBulan(bln)
                    },
                )
                }

                }

                if (tampilScanForm) {
                    DialogScanBarcode(
                        judul = "Scan Barcode Barang",
                        pesanStatus = statusScanForm,
                        onKirimBarcodeMentah = { raw ->
                            barcode = raw
                            onCekBarcodeForm(raw) { msg -> statusScanForm = msg }
                            tampilScanForm = false
                        },
                        onTutup = { tampilScanForm = false },
                    )
                }

                // Footer tetap di luar area gulir: selalu di atas keyboard dan tombol navigasi
                HorizontalDivider(thickness = 1.dp, color = AtaBorder)
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(Color.White)
                        .padding(horizontal = 20.dp, vertical = 12.dp)
                        .testTag("footer_sheet_tambah_barang"),
                ) {
                    if (!pesanSukses.isNullOrEmpty()) {
                        Text(
                            text = pesanSukses,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.sp,
                            color = AtaEmerald,
                            modifier = Modifier
                                .padding(bottom = 8.dp)
                                .testTag("pesan_sukses_sheet_barang"),
                        )
                    }

                    if (!peringatanNamaSama.isNullOrEmpty()) {
                        BannerKonfirmasiNamaSama(
                            pesan = peringatanNamaSama,
                            onBatal = onBatalKonfirmasi,
                            onTetapSimpan = {
                                val ok = onSimpan(
                                    nama,
                                    kategori,
                                    avatarSimbol,
                                    hargaJualDigit,
                                    hargaGrosirDigit,
                                    hargaBeliDigit,
                                    satuanEfektif,
                                    barcode,
                                    skuOpsional,
                                    bolehPecahanDasar,
                                    satuanTambahan,
                                    pinOwner,
                                    true,
                                    modeTambahLagiTerakhir,
                                )
                                if (ok && modeTambahLagiTerakhir) bersihkanForm()
                            },
                        )
                        Spacer(modifier = Modifier.height(8.dp))
                    }

                    if (!pesanError.isNullOrEmpty()) {
                        Text(
                            text = pesanError,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.sp,
                            color = AtaRed,
                            modifier = Modifier
                                .padding(bottom = 8.dp)
                                .testTag("pesan_error_barang"),
                        )
                    }

                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        TombolAksiSheet(
                            teks = "Simpan & Tambah Lagi",
                            utama = false,
                            tag = "btn_simpan_dan_tambah_lagi",
                            modifier = Modifier.weight(1f),
                            onClick = {
                                modeTambahLagiTerakhir = true
                                val ok = onSimpan(
                                    nama,
                                    kategori,
                                    avatarSimbol,
                                    hargaJualDigit,
                                    hargaGrosirDigit,
                                    hargaBeliDigit,
                                    satuanEfektif,
                                    barcode,
                                    skuOpsional,
                                    bolehPecahanDasar,
                                    satuanTambahan,
                                    pinOwner,
                                    false,
                                    true,
                                )
                                if (ok) bersihkanForm() else pinOwner = ""
                            },
                        )
                        TombolAksiSheet(
                            teks = "Simpan Barang",
                            utama = true,
                            tag = "btn_simpan_barang",
                            modifier = Modifier.weight(1f),
                            onClick = {
                                modeTambahLagiTerakhir = false
                                val ok = onSimpan(
                                    nama,
                                    kategori,
                                    avatarSimbol,
                                    hargaJualDigit,
                                    hargaGrosirDigit,
                                    hargaBeliDigit,
                                    satuanEfektif,
                                    barcode,
                                    skuOpsional,
                                    bolehPecahanDasar,
                                    satuanTambahan,
                                    pinOwner,
                                    false,
                                    false,
                                )
                                if (!ok) pinOwner = ""
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun KartuSatuanTambahanInput(
    indeks: Int,
    item: SatuanTambahanUi,
    formatDigitRupiah: (String) -> String,
    onUbah: (SatuanTambahanUi) -> Unit,
    onHapus: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(AtaSurfaceSoft)
            .border(1.dp, AtaBorder, RoundedCornerShape(12.dp))
            .padding(10.dp),
    ) {
        Row(
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(
                text = "Satuan tambahan #${indeks + 1}",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.SemiBold,
                fontSize = 11.5.sp,
                color = AtaSlateDark,
            )
            Text(
                text = "Hapus",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.SemiBold,
                fontSize = 11.sp,
                color = AtaRed,
                modifier = Modifier.clickable(onClick = onHapus),
            )
        }
        Spacer(modifier = Modifier.height(6.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(modifier = Modifier.weight(1f)) {
                KotakInputSederhana(
                    nilai = item.namaSatuan,
                    placeholder = "Nama (mis. Slop / Dus / Ons)",
                    onNilaiBerubah = { onUbah(item.copy(namaSatuan = it)) },
                )
            }
            Column(modifier = Modifier.weight(0.7f)) {
                KotakInputSederhana(
                    nilai = item.isiKonversiTeks,
                    placeholder = "Isi (mis. 10 / 0,1)",
                    onNilaiBerubah = { onUbah(item.copy(isiKonversiTeks = it)) },
                )
            }
        }
        Spacer(modifier = Modifier.height(6.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(modifier = Modifier.weight(1f)) {
                KotakInputSederhana(
                    nilai = formatDigitRupiah(item.hargaEceranDigit),
                    placeholder = "Harga eceran",
                    keyboardType = KeyboardType.Number,
                    onNilaiBerubah = { onUbah(item.copy(hargaEceranDigit = it.filter { c -> c.isDigit() })) },
                )
            }
            Column(modifier = Modifier.weight(1f)) {
                KotakInputSederhana(
                    nilai = formatDigitRupiah(item.hargaGrosirDigit),
                    placeholder = "Grosir (opsional)",
                    keyboardType = KeyboardType.Number,
                    onNilaiBerubah = { onUbah(item.copy(hargaGrosirDigit = it.filter { c -> c.isDigit() })) },
                )
            }
        }
        Spacer(modifier = Modifier.height(6.dp))
        KotakInputSederhana(
            nilai = item.barcode,
            placeholder = "Barcode satuan ini (opsional)",
            onNilaiBerubah = { onUbah(item.copy(barcode = it)) },
        )
        Spacer(modifier = Modifier.height(4.dp))
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(
                text = "Boleh pecahan / timbang",
                fontFamily = PlusJakartaSans,
                fontSize = 11.5.sp,
                color = AtaSlateMuted,
            )
            Switch(
                checked = item.bolehPecahan,
                onCheckedChange = { onUbah(item.copy(bolehPecahan = it)) },
            )
        }
    }
}

@Composable
private fun BannerKonfirmasiNamaSama(
    pesan: String,
    onBatal: () -> Unit,
    onTetapSimpan: () -> Unit,
) {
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
            text = pesan,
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
                    .clickable(onClick = onBatal),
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
                    .clickable(onClick = onTetapSimpan)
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

@Composable
private fun ChipOpsi(label: String, aktif: Boolean, onClick: () -> Unit) {
    Text(
        text = label,
        fontFamily = PlusJakartaSans,
        fontWeight = FontWeight.SemiBold,
        fontSize = 11.5.sp,
        color = if (aktif) Color.White else AtaSlateDark,
        modifier = Modifier
            .clip(RoundedCornerShape(8.dp))
            .background(if (aktif) AtaSlateDark else Color.White)
            .border(1.dp, if (aktif) AtaSlateDark else AtaBorder, RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp),
    )
}

@Composable
private fun TombolAksiSheet(
    teks: String,
    utama: Boolean,
    tag: String,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = if (utama) AtaSlateDark else Color.White,
        border = if (utama) null else BorderStroke(1.dp, AtaSlateDark),
        modifier = modifier
            .height(46.dp)
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            .testTag(tag),
    ) {
        Box(contentAlignment = Alignment.Center) {
            Text(
                text = teks,
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.SemiBold,
                fontSize = if (utama) 13.5.sp else 12.sp,
                color = if (utama) Color.White else AtaSlateDark,
            )
        }
    }
}

@Composable
internal fun LabelInput(teks: String) {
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
internal fun KotakInputSederhana(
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
                fontSize = 12.5.sp,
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
                fontSize = 13.sp,
                color = AtaInk,
            ),
            keyboardOptions = KeyboardOptions(keyboardType = keyboardType),
            visualTransformation = if (rahasia) {
                PasswordVisualTransformation()
            } else {
                VisualTransformation.None
            },
            modifier = modifier.fillMaxWidth(),
        )
    }
}
