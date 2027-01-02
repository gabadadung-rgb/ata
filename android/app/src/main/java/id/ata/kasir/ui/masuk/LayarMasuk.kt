package id.ata.kasir.ui.masuk

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ModeLatihanKonfig
import id.ata.kasir.R
import id.ata.kasir.TeksPesanAwam
import id.ata.kasir.ui.komponen.FooterTerenkripsi
import id.ata.kasir.ui.komponen.LatarIlustrasiUmkm
import id.ata.kasir.ui.komponen.LogoAta
import id.ata.kasir.ui.komponen.TitikStatusKoneksi
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaBorderStrong
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateHint
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.AtaSurfaceSoft
import id.ata.kasir.ui.theme.PlusJakartaSans
import kotlin.math.roundToInt
import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUserSummary
import uniffi.ata_ffi.FfiViewState

private const val PANJANG_PIN = 6

@Composable
fun LayarMasuk(
    viewState: FfiViewState?,
    dataTerenkripsi: Boolean,
    modeLatihanAktif: Boolean,
    pesanErrorLayar: String?,
    pesanErrorPin: String?,
    kodeErrorFatal: FfiUiErrorCode?,
    onToggleModeLatihan: () -> Unit,
    onBukaDaftar: () -> Unit,
    onKirimLogin: (ByteArray, String) -> Boolean,
    onHapusErrorPin: () -> Unit,
    onCobaLagi: () -> Unit,
    pesanErrorPemulihan: String? = null,
    pesanSuksesPemulihan: String? = null,
    onResetPinPemulihan: (kodePemulihan: String, pinBaru: String) -> Unit = { _, _ -> },
    onPulihkanCadangan: (base64Cadangan: String, kodePemulihan: String, pinBaru: String) -> Unit = { _, _, _ -> },
) {
    var penggunaTerpilih by remember(modeLatihanAktif) { mutableStateOf<FfiUserSummary?>(null) }
    var dropdownTerbuka by remember { mutableStateOf(false) }
    var pinMasukan by remember { mutableStateOf("") }
    var tampilDialogPemulihan by remember { mutableStateOf(false) }
    var tabAwalPulih by remember { mutableStateOf(false) }
    val geserGuncang = remember { Animatable(0f) }

    // Sinkronkan status pengguna terpilih dari Rust setiap kali ViewState disegarkan.
    val daftarPengguna = viewState?.users.orEmpty()
    val aktifTerpilih = penggunaTerpilih?.let { pilih ->
        daftarPengguna.find { it.userId.contentEquals(pilih.userId) }
    }

    LaunchedEffect(pesanErrorPin) {
        if (!pesanErrorPin.isNullOrEmpty()) {
            geserGuncang.snapTo(0f)
            geserGuncang.animateTo(-16f, tween(50))
            geserGuncang.animateTo(16f, tween(60))
            geserGuncang.animateTo(-10f, tween(50))
            geserGuncang.animateTo(10f, tween(50))
            geserGuncang.animateTo(0f, tween(50))
        }
    }

    val tekanAngka: (String) -> Unit = { digit ->
        val target = aktifTerpilih
        if (target != null && !target.isLocked && pinMasukan.length < PANJANG_PIN) {
            onHapusErrorPin()
            val baru = pinMasukan + digit
            pinMasukan = baru
            if (baru.length == PANJANG_PIN) {
                val berhasil = onKirimLogin(target.userId, baru)
                if (!berhasil) {
                    pinMasukan = ""
                }
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.White),
    ) {
        LatarIlustrasiUmkm(modifier = Modifier.align(Alignment.BottomCenter))

        Column(
            verticalArrangement = Arrangement.SpaceBetween,
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .padding(horizontal = 24.dp, vertical = 16.dp),
        ) {
            // Header: Mode Latihan (hanya DEBUG) + titik status koneksi nyata dari Rust
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    if (ModeLatihanKonfig.TERSEDIA) {
                        ModeLatihanKonfig.Tombol(
                            aktif = modeLatihanAktif,
                            onToggle = onToggleModeLatihan,
                            modifier = Modifier.testTag("btn_mode_latihan"),
                        )
                    } else {
                        Spacer(modifier = Modifier.width(1.dp))
                    }

                    if (viewState != null) {
                        TitikStatusKoneksi(terhubung = viewState.sync.connected)
                    }
                }

                if (ModeLatihanKonfig.TERSEDIA && modeLatihanAktif) {
                    Spacer(modifier = Modifier.height(12.dp))
                    ModeLatihanKonfig.Banner(
                        onKeluar = onToggleModeLatihan,
                        modifier = Modifier.testTag("banner_mode_latihan"),
                    )
                }
            }

            // Konten Utama
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
            ) {
                val modePin = aktifTerpilih != null
                LogoAta(
                    ukuranIkon = if (modePin) 36.dp else 44.dp,
                    ukuranTeks = if (modePin) 30.sp else 36.sp,
                )
                Spacer(modifier = Modifier.height(if (modePin) 18.dp else 30.dp))

                when {
                    kodeErrorFatal == FfiUiErrorCode.DEVICE_NOT_READY || viewState == null -> {
                        KartuPesanAwam(
                            pesan = pesanErrorLayar ?: TeksPesanAwam.untukKode(FfiUiErrorCode.DEVICE_NOT_READY),
                            tombolTeks = "Coba Lagi",
                            onAksi = onCobaLagi,
                            tag = "pesan_device_not_ready",
                        )
                    }
                    else -> {
                        // Label "Masuk" + dropdown akun (avatar inisial + nama saja, tanpa label peran)
                        Column(modifier = Modifier.fillMaxWidth()) {
                            Text(
                                text = "Masuk",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 12.5.sp,
                                color = AtaSlateMuted,
                                modifier = Modifier.padding(start = 2.dp, bottom = 6.dp),
                            )

                            Surface(
                                shape = RoundedCornerShape(16.dp),
                                color = Color.White,
                                border = BorderStroke(
                                    1.dp,
                                    if (dropdownTerbuka) AtaSlateDark else AtaBorder,
                                ),
                                shadowElevation = 2.dp,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(56.dp)
                                    .clip(RoundedCornerShape(16.dp))
                                    .clickable {
                                        dropdownTerbuka = !dropdownTerbuka
                                    }
                                    .testTag("dropdown_akun"),
                            ) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    modifier = Modifier
                                        .fillMaxSize()
                                        .padding(horizontal = 16.dp),
                                ) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        modifier = Modifier.weight(1f),
                                    ) {
                                        AvatarAkun(
                                            nama = aktifTerpilih?.name,
                                            terpilih = aktifTerpilih != null,
                                        )
                                        Spacer(modifier = Modifier.width(12.dp))
                                        Text(
                                            text = aktifTerpilih?.name ?: "Pilih akun",
                                            fontFamily = PlusJakartaSans,
                                            fontWeight = if (aktifTerpilih != null) FontWeight.SemiBold else FontWeight.Medium,
                                            fontSize = 15.sp,
                                            color = if (aktifTerpilih != null) AtaInk else AtaSlateHint,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    Image(
                                        painter = painterResource(id = R.drawable.ic_ata_chevron_down),
                                        contentDescription = null,
                                        modifier = Modifier
                                            .size(20.dp)
                                            .rotate(if (dropdownTerbuka) 180f else 0f),
                                    )
                                }
                            }

                            if (dropdownTerbuka) {
                                Spacer(modifier = Modifier.height(6.dp))
                                Surface(
                                    shape = RoundedCornerShape(16.dp),
                                    color = Color.White,
                                    border = BorderStroke(1.dp, AtaBorder),
                                    shadowElevation = 6.dp,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .testTag("daftar_akun"),
                                ) {
                                    if (daftarPengguna.isEmpty()) {
                                        Text(
                                            text = "Belum ada akun",
                                            fontFamily = PlusJakartaSans,
                                            fontWeight = FontWeight.Medium,
                                            fontSize = 14.sp,
                                            color = AtaSlateHint,
                                            textAlign = TextAlign.Center,
                                            modifier = Modifier
                                                .fillMaxWidth()
                                                .padding(vertical = 16.dp, horizontal = 16.dp),
                                        )
                                    } else {
                                        LazyColumn(
                                            modifier = Modifier
                                                .fillMaxWidth()
                                                .padding(vertical = 6.dp),
                                        ) {
                                            items(daftarPengguna, key = { it.userId.toList().hashCode() }) { akun ->
                                                val sedangDipilih = aktifTerpilih != null &&
                                                    aktifTerpilih.userId.contentEquals(akun.userId)
                                                Row(
                                                    verticalAlignment = Alignment.CenterVertically,
                                                    horizontalArrangement = Arrangement.Start,
                                                    modifier = Modifier
                                                        .fillMaxWidth()
                                                        .background(if (sedangDipilih) AtaSurfaceSoft else Color.White)
                                                        .clickable {
                                                            penggunaTerpilih = akun
                                                            dropdownTerbuka = false
                                                            pinMasukan = ""
                                                            onHapusErrorPin()
                                                        }
                                                        .padding(horizontal = 16.dp, vertical = 12.dp),
                                                ) {
                                                    AvatarAkun(
                                                        nama = akun.name,
                                                        terpilih = sedangDipilih,
                                                    )
                                                    Spacer(modifier = Modifier.width(12.dp))
                                                    Text(
                                                        text = akun.name,
                                                        fontFamily = PlusJakartaSans,
                                                        fontWeight = if (sedangDipilih) FontWeight.SemiBold else FontWeight.Medium,
                                                        fontSize = 15.sp,
                                                        color = if (sedangDipilih) AtaSlateDark else AtaInk,
                                                        maxLines = 1,
                                                        overflow = TextOverflow.Ellipsis,
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Tautan "Belum punya akun? Daftar" hanya muncul pada build DEBUG
                        // dan disembunyikan saat keypad PIN terbuka (persis HTML).
                        if (aktifTerpilih == null && id.ata.kasir.DaftarLokalKonfig.TERSEDIA) {
                            Spacer(modifier = Modifier.height(20.dp))
                            id.ata.kasir.DaftarLokalKonfig.TautanBelumPunyaAkun(
                                onBukaDaftar = onBukaDaftar,
                            )
                        }

                        if (aktifTerpilih == null) {
                            Spacer(modifier = Modifier.height(10.dp))
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(16.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    text = "Lupa PIN?",
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 12.5.sp,
                                    color = AtaSlateMuted,
                                    modifier = Modifier
                                        .clickable {
                                            tabAwalPulih = false
                                            tampilDialogPemulihan = true
                                        }
                                        .testTag("btn_lupa_pin_masuk"),
                                )
                                Text(
                                    text = "Pulihkan Cadangan",
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 12.5.sp,
                                    color = AtaSlateMuted,
                                    modifier = Modifier
                                        .clickable {
                                            tabAwalPulih = true
                                            tampilDialogPemulihan = true
                                        }
                                        .testTag("btn_pulihkan_cadangan_masuk"),
                                )
                            }
                        }

                        // Titik PIN 6 digit & keypad satu tangan (muncul setelah akun dipilih)
                        if (aktifTerpilih != null) {
                            Spacer(modifier = Modifier.height(22.dp))

                            Row(
                                horizontalArrangement = Arrangement.spacedBy(14.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier
                                    .offset { IntOffset(geserGuncang.value.roundToInt(), 0) }
                                    .testTag("indikator_pin"),
                            ) {
                                repeat(PANJANG_PIN) { indeks ->
                                    val terisi = indeks < pinMasukan.length
                                    val warnaError = !pesanErrorPin.isNullOrEmpty() && terisi
                                    Box(
                                        modifier = Modifier
                                            .size(12.dp)
                                            .clip(CircleShape)
                                            .background(
                                                when {
                                                    warnaError -> AtaRed
                                                    terisi -> AtaSlateDark
                                                    else -> Color.Transparent
                                                },
                                            )
                                            .border(
                                                width = 1.5.dp,
                                                color = when {
                                                    warnaError -> AtaRed
                                                    terisi -> AtaSlateDark
                                                    else -> AtaBorderStrong
                                                },
                                                shape = CircleShape,
                                            ),
                                    )
                                }
                            }

                            Spacer(modifier = Modifier.height(10.dp))

                            val pesanStatusPin = when {
                                aktifTerpilih.isLocked -> TeksPesanAwam.pesanTerkunci(
                                    aktifTerpilih.lockedRemainingMinutes,
                                )
                                !pesanErrorPin.isNullOrEmpty() -> pesanErrorPin
                                else -> ""
                            }
                            Text(
                                text = pesanStatusPin,
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.Medium,
                                fontSize = 12.5.sp,
                                color = AtaRed,
                                textAlign = TextAlign.Center,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(36.dp)
                                    .testTag("pesan_status_pin"),
                            )

                            KeypadPin(
                                aktif = !aktifTerpilih.isLocked,
                                onAngka = tekanAngka,
                                onGanti = {
                                    penggunaTerpilih = null
                                    pinMasukan = ""
                                    onHapusErrorPin()
                                },
                                onHapus = {
                                    if (pinMasukan.isNotEmpty()) {
                                        pinMasukan = pinMasukan.dropLast(1)
                                    }
                                    onHapusErrorPin()
                                },
                            )
                        }
                    }
                }
            }

            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                modifier = Modifier.fillMaxWidth(),
            ) {
                FooterTerenkripsi(dataTerenkripsi = dataTerenkripsi)
                if (id.ata.kasir.BuildConfig.DEBUG && id.ata.kasir.BuildConfig.DEBUG_BUILD_INFO.isNotEmpty()) {
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = id.ata.kasir.BuildConfig.DEBUG_BUILD_INFO,
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Normal,
                        fontSize = 10.sp,
                        color = AtaSlateHint,
                        modifier = Modifier.testTag("teks_versi_debug"),
                    )
                }
            }
        }

        if (tampilDialogPemulihan) {
            id.ata.kasir.ui.komponen.DialogPemulihanMasuk(
                tabAwalPulih = tabAwalPulih,
                pesanError = pesanErrorPemulihan,
                pesanSukses = pesanSuksesPemulihan,
                onResetPin = onResetPinPemulihan,
                onPulihkanCadangan = onPulihkanCadangan,
                onTutup = { tampilDialogPemulihan = false },
            )
        }
    }
}

@Composable
private fun AvatarAkun(
    nama: String?,
    terpilih: Boolean,
) {
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(32.dp)
            .clip(CircleShape)
            .background(if (terpilih) AtaSlateDark else AtaSurfaceSoft),
    ) {
        if (nama == null) {
            Image(
                painter = painterResource(id = R.drawable.ic_ata_user),
                contentDescription = null,
                modifier = Modifier.size(16.dp),
            )
        } else {
            val inisial = nama.firstOrNull()?.uppercase() ?: "?"
            Text(
                text = inisial,
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.Bold,
                fontSize = 13.sp,
                color = if (terpilih) Color.White else AtaSlateMuted,
            )
        }
    }
}

@Composable
private fun KartuPesanAwam(
    pesan: String,
    tombolTeks: String?,
    onAksi: (() -> Unit)?,
    tag: String,
) {
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = AtaSurfaceSoft,
        border = BorderStroke(1.dp, AtaBorder),
        modifier = Modifier
            .fillMaxWidth()
            .testTag(tag),
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier.padding(20.dp),
        ) {
            Text(
                text = pesan,
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.Medium,
                fontSize = 14.sp,
                color = AtaInk,
                textAlign = TextAlign.Center,
            )
            if (tombolTeks != null && onAksi != null) {
                Spacer(modifier = Modifier.height(14.dp))
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = AtaSlateDark,
                    modifier = Modifier
                        .clip(RoundedCornerShape(12.dp))
                        .clickable(onClick = onAksi),
                ) {
                    Text(
                        text = tombolTeks,
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 14.sp,
                        color = Color.White,
                        modifier = Modifier.padding(horizontal = 20.dp, vertical = 10.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun KeypadPin(
    aktif: Boolean,
    onAngka: (String) -> Unit,
    onGanti: () -> Unit,
    onHapus: () -> Unit,
) {
    val baris = listOf(
        listOf("1", "2", "3"),
        listOf("4", "5", "6"),
        listOf("7", "8", "9"),
    )
    Column(
        verticalArrangement = Arrangement.spacedBy(6.dp),
        modifier = Modifier.widthIn(max = 280.dp).fillMaxWidth(),
    ) {
        baris.forEach { satuBaris ->
            Row(
                horizontalArrangement = Arrangement.spacedBy(20.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                satuBaris.forEach { angka ->
                    TombolKeypad(
                        teks = angka,
                        aktif = aktif,
                        onClick = { onAngka(angka) },
                        modifier = Modifier
                            .weight(1f)
                            .testTag("pin_key_$angka"),
                    )
                }
            }
        }
        Row(
            horizontalArrangement = Arrangement.spacedBy(20.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            TombolKeypad(
                teks = "Ganti",
                aktif = true,
                warnaTeks = AtaSlateMuted,
                ukuranFont = 13.sp,
                onClick = onGanti,
                modifier = Modifier
                    .weight(1f)
                    .testTag("btn_ganti_akun"),
            )
            TombolKeypad(
                teks = "0",
                aktif = aktif,
                onClick = { onAngka("0") },
                modifier = Modifier
                    .weight(1f)
                    .testTag("pin_key_0"),
            )
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .weight(1f)
                    .height(56.dp)
                    .clip(CircleShape)
                    .clickable(enabled = aktif, onClick = onHapus)
                    .semantics { contentDescription = "Hapus digit" }
                    .testTag("pin_key_hapus"),
            ) {
                Image(
                    painter = painterResource(id = R.drawable.ic_ata_backspace),
                    contentDescription = null,
                    alpha = if (aktif) 1f else 0.4f,
                    modifier = Modifier.size(24.dp),
                )
            }
        }
    }
}

@Composable
private fun TombolKeypad(
    teks: String,
    aktif: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    warnaTeks: Color = AtaInk,
    ukuranFont: androidx.compose.ui.unit.TextUnit = 22.sp,
) {
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .height(56.dp)
            .clip(CircleShape)
            .clickable(enabled = aktif, onClick = onClick),
    ) {
        Text(
            text = teks,
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.Medium,
            fontSize = ukuranFont,
            color = if (aktif) warnaTeks else AtaSlateHint,
        )
    }
}
