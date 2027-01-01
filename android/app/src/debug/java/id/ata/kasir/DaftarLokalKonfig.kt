package id.ata.kasir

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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.komponen.FooterTerenkripsi
import id.ata.kasir.ui.komponen.LatarIlustrasiUmkm
import id.ata.kasir.ui.komponen.LogoAta
import id.ata.kasir.ui.komponen.TitikStatusKoneksi
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateHint
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiViewState

/**
 * Jalur pendaftaran akun lokal sementara khusus APK DEBUG (`feature = "daftar-lokal"`).
 * Memakai database dan kunci terpisah dari toko asli maupun Mode Latihan.
 * Berkas ini tidak ikut dikompilasi pada build rilis.
 */
object DaftarLokalKonfig {
    const val TERSEDIA: Boolean = true
    const val NAMA_DB: String = "ata_daftar_lokal.db"
    const val ALIAS_PEMBUNGKUS: String = "ata.daftar_lokal.v1"
    const val NAMA_BERKAS_KUNCI: String = "ata_daftar_lokal.wrap"

    fun daftarAkun(
        mesin: FfiMesinKasir,
        namaToko: String,
        namaLengkap: String,
        email: String,
        pin: String,
    ): FfiViewState {
        return mesin.daftarAkunLokal(
            namaToko = namaToko,
            namaLengkap = namaLengkap,
            email = email,
            pin = pin,
        )
    }

    @Composable
    fun TautanBelumPunyaAkun(
        onBukaDaftar: () -> Unit,
        modifier: Modifier = Modifier,
    ) {
        Row(
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically,
            modifier = modifier.fillMaxWidth(),
        ) {
            Text(
                text = "Belum punya akun?",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.Normal,
                fontSize = 13.5.sp,
                color = AtaSlateMuted,
            )
            Spacer(modifier = Modifier.width(4.dp))
            Text(
                text = "Daftar",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.SemiBold,
                fontSize = 13.5.sp,
                color = AtaSlateDark,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .clickable(onClick = onBukaDaftar)
                    .padding(horizontal = 4.dp, vertical = 2.dp)
                    .testTag("btn_buka_daftar"),
            )
        }
    }

    @Composable
    fun LayarDaftarAkun(
        dataTerenkripsi: Boolean,
        modeLatihanAktif: Boolean,
        terhubung: Boolean,
        pesanError: String?,
        onKembaliMasuk: () -> Unit,
        onHapusError: () -> Unit,
        onKirimDaftar: (String, String, String, String) -> Unit,
    ) {
        var namaToko by remember { mutableStateOf("") }
        var namaLengkap by remember { mutableStateOf("") }
        var email by remember { mutableStateOf("") }
        var pin by remember { mutableStateOf("") }
        val focusManager = LocalFocusManager.current
        val keyboardController = LocalSoftwareKeyboardController.current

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
                // Header: panah kembali + logo ata ringkas + badge LATIHAN + titik koneksi
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(
                            contentAlignment = Alignment.Center,
                            modifier = Modifier
                                .size(36.dp)
                                .clip(RoundedCornerShape(999.dp))
                                .clickable {
                                    focusManager.clearFocus()
                                    keyboardController?.hide()
                                    onKembaliMasuk()
                                }
                                .testTag("btn_kembali_masuk"),
                        ) {
                            Image(
                                painter = painterResource(id = R.drawable.ic_ata_arrow_left),
                                contentDescription = "Kembali ke Login",
                                modifier = Modifier.size(20.dp),
                            )
                        }
                        Spacer(modifier = Modifier.width(6.dp))
                        LogoAta(ukuranIkon = 30.dp, ukuranTeks = 24.sp)
                        if (modeLatihanAktif) {
                            Spacer(modifier = Modifier.width(8.dp))
                            Text(
                                text = "LATIHAN",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.Bold,
                                fontSize = 10.sp,
                                letterSpacing = 0.8.sp,
                                color = AtaAmberText,
                                modifier = Modifier
                                    .clip(RoundedCornerShape(999.dp))
                                    .background(AtaAmberBg)
                                    .border(1.dp, AtaAmberBorder, RoundedCornerShape(999.dp))
                                    .padding(horizontal = 8.dp, vertical = 3.dp),
                            )
                        }
                    }

                    TitikStatusKoneksi(terhubung = terhubung)
                }

                // Form Daftar akun persis HTML
                Column(
                    verticalArrangement = Arrangement.Center,
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .verticalScroll(rememberScrollState())
                        .padding(vertical = 16.dp),
                ) {
                    Text(
                        text = "Daftar akun",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Bold,
                        fontSize = 22.sp,
                        letterSpacing = (-0.6).sp,
                        color = AtaSlateDark,
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = "Buat akun toko baru untuk mulai menggunakan ata.",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Normal,
                        fontSize = 13.5.sp,
                        color = AtaSlateMuted,
                    )
                    Spacer(modifier = Modifier.height(22.dp))

                    KolomInputDaftar(
                        label = "Nama Toko",
                        nilai = namaToko,
                        placeholder = "Contoh: Warung Maju Jaya",
                        keyboardType = KeyboardType.Text,
                        isPassword = false,
                        tag = "input_reg_store",
                        onUbah = {
                            onHapusError()
                            namaToko = it
                        },
                    )
                    Spacer(modifier = Modifier.height(14.dp))

                    KolomInputDaftar(
                        label = "Nama Lengkap",
                        nilai = namaLengkap,
                        placeholder = "Contoh: Rina Wijaya",
                        keyboardType = KeyboardType.Text,
                        isPassword = false,
                        tag = "input_reg_name",
                        onUbah = {
                            onHapusError()
                            namaLengkap = it
                        },
                    )
                    Spacer(modifier = Modifier.height(14.dp))

                    KolomInputDaftar(
                        label = "Email",
                        nilai = email,
                        placeholder = "nama@email.com",
                        keyboardType = KeyboardType.Email,
                        isPassword = false,
                        tag = "input_reg_email",
                        onUbah = {
                            onHapusError()
                            email = it
                        },
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = "Opsional · untuk pemulihan akun & notifikasi",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Normal,
                        fontSize = 11.5.sp,
                        color = AtaSlateHint,
                        modifier = Modifier.padding(start = 2.dp),
                    )
                    Spacer(modifier = Modifier.height(14.dp))

                    KolomInputDaftar(
                        label = "PIN 6 Digit",
                        nilai = pin,
                        placeholder = "Masukkan 6 angka",
                        keyboardType = KeyboardType.NumberPassword,
                        isPassword = true,
                        tag = "input_reg_pin",
                        onUbah = { mentah ->
                            onHapusError()
                            if (uniffi.ata_ffi.validasiInputPinFfi(mentah)) {
                                pin = mentah
                            }
                        },
                    )

                    if (!pesanError.isNullOrEmpty()) {
                        Spacer(modifier = Modifier.height(12.dp))
                        Text(
                            text = pesanError,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Medium,
                            fontSize = 12.5.sp,
                            color = AtaRed,
                            modifier = Modifier.testTag("pesan_error_daftar"),
                        )
                    }

                    Spacer(modifier = Modifier.height(22.dp))

                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = AtaSlateDark,
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(48.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .clickable {
                                focusManager.clearFocus()
                                keyboardController?.hide()
                                onKirimDaftar(namaToko, namaLengkap, email, pin)
                            }
                            .testTag("btn_daftar_dan_masuk"),
                    ) {
                        Box(contentAlignment = Alignment.Center) {
                            Text(
                                text = "Daftar & Masuk",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 15.sp,
                                color = Color.White,
                            )
                        }
                    }

                    Spacer(modifier = Modifier.height(18.dp))

                    Row(
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(
                            text = "Sudah punya akun?",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Normal,
                            fontSize = 13.5.sp,
                            color = AtaSlateMuted,
                        )
                        Spacer(modifier = Modifier.width(4.dp))
                        Text(
                            text = "Masuk",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 13.5.sp,
                            color = AtaSlateDark,
                            modifier = Modifier
                                .clip(RoundedCornerShape(6.dp))
                                .clickable(onClick = onKembaliMasuk)
                                .padding(horizontal = 4.dp, vertical = 2.dp)
                                .testTag("btn_sudah_punya_akun"),
                        )
                    }
                }

                FooterTerenkripsi(dataTerenkripsi = dataTerenkripsi)
            }
        }
    }

    @Composable
    private fun KolomInputDaftar(
        label: String,
        nilai: String,
        placeholder: String,
        keyboardType: KeyboardType,
        isPassword: Boolean,
        tag: String,
        onUbah: (String) -> Unit,
    ) {
        Column(modifier = Modifier.fillMaxWidth()) {
            Text(
                text = label,
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.SemiBold,
                fontSize = 12.5.sp,
                color = AtaSlateMuted,
                modifier = Modifier.padding(bottom = 6.dp),
            )
            Surface(
                shape = RoundedCornerShape(12.dp),
                color = Color.White,
                border = BorderStroke(1.dp, AtaBorder),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Box(
                    contentAlignment = Alignment.CenterStart,
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(horizontal = 16.dp),
                ) {
                    if (nilai.isEmpty()) {
                        Text(
                            text = placeholder,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Normal,
                            fontSize = 14.5.sp,
                            color = AtaSlateHint,
                        )
                    }
                    BasicTextField(
                        value = nilai,
                        onValueChange = onUbah,
                        singleLine = true,
                        visualTransformation = if (isPassword && nilai.isNotEmpty()) {
                            PasswordVisualTransformation()
                        } else {
                            androidx.compose.ui.text.input.VisualTransformation.None
                        },
                        keyboardOptions = KeyboardOptions(keyboardType = keyboardType),
                        textStyle = TextStyle(
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Normal,
                            fontSize = 14.5.sp,
                            letterSpacing = if (isPassword && nilai.isNotEmpty()) 3.sp else 0.sp,
                            color = AtaInk,
                        ),
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag(tag),
                    )
                }
            }
        }
    }
}
