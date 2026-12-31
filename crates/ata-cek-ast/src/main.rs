//! Alat pemeriksa AST Rust (PR-K1) memakai `syn` (`=2.0.119`, fitur `full` & `visit`).
//!
//! Tidak ada crate aplikasi yang boleh bergantung pada crate ini.
//! Seluruh kegagalan (berkas tidak terbaca, parse gagal, daftar kosong, atau
//! item tidak terdaftar) keluar dengan kode `1` (gagal keras, tidak pernah dilewati).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use syn::visit::{self, Visit};
use syn::{
    Abi, Attribute, Expr, ExprCall, ExprLit, ExprMethodCall, ImplItemFn, Item, ItemFn,
    ItemForeignMod, ItemImpl, ItemMod, ItemTrait, ItemUse, Lit, Macro, TraitItemFn, Type,
    TypeBareFn, UseTree, Visibility,
};

const METODE_ROUTE_SERVER: &[&str] = &[
    "route",
    "route_service",
    "nest",
    "nest_service",
    "merge",
    "fallback",
    "fallback_service",
    "route_layer",
    "method_routing",
];

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let Some(cmd) = args.get(1).map(String::as_str) else {
        eprintln!(
            "Pemakaian:\n  ata-cek-ast core <dir_src> <dir_tests> <file_daftar> [--cetak]\n  ata-cek-ast server <dir_src> <file_daftar> [--cetak]\n  ata-cek-ast ffi-exports <file_pipeline> <file_daftar> [--cetak]\n  ata-cek-ast abi <root_repo>\n  ata-cek-ast crates <root_repo> <file_conf>"
        );
        return ExitCode::FAILURE;
    };

    let cetak = args.iter().any(|a| a == "--cetak");
    let hasil = match cmd {
        "core" => {
            let (Some(dir_src), Some(dir_tests), Some(file_izin)) =
                (args.get(2), args.get(3), args.get(4))
            else {
                eprintln!("Argumen 'core' tidak lengkap.");
                return ExitCode::FAILURE;
            };
            let file_utang = args
                .get(5)
                .filter(|a| a.as_str() != "--cetak")
                .map_or(file_izin, |a| a);
            jalankan_core(
                Path::new(dir_src),
                Path::new(dir_tests),
                Path::new(file_izin),
                Path::new(file_utang),
                cetak,
            )
        }
        "server" => {
            let (Some(dir_src), Some(file_daftar)) = (args.get(2), args.get(3)) else {
                eprintln!("Argumen 'server' tidak lengkap.");
                return ExitCode::FAILURE;
            };
            jalankan_server(Path::new(dir_src), Path::new(file_daftar), cetak)
        }
        "ffi-exports" => {
            let (Some(file_pipeline), Some(file_daftar)) = (args.get(2), args.get(3)) else {
                eprintln!("Argumen 'ffi-exports' tidak lengkap.");
                return ExitCode::FAILURE;
            };
            jalankan_ffi_exports(Path::new(file_pipeline), Path::new(file_daftar), cetak)
        }
        "abi" => {
            let Some(root_repo) = args.get(2) else {
                eprintln!("Argumen 'abi' tidak lengkap.");
                return ExitCode::FAILURE;
            };
            jalankan_abi(Path::new(root_repo))
        }
        "crates" => {
            let (Some(root_repo), Some(file_conf)) = (args.get(2), args.get(3)) else {
                eprintln!("Argumen 'crates' tidak lengkap.");
                return ExitCode::FAILURE;
            };
            jalankan_crates(Path::new(root_repo), Path::new(file_conf))
        }
        lain => {
            eprintln!("Perintah tidak dikenal: {lain}");
            return ExitCode::FAILURE;
        }
    };

    match hasil {
        Ok(()) => ExitCode::SUCCESS,
        Err(pesan) => {
            eprintln!("GAGAL [ata-cek-ast]: {pesan}");
            ExitCode::FAILURE
        }
    }
}

fn kumpulkan_rs(dir: &Path, keluar: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("direktori tidak ditemukan: {}", dir.display()));
    }
    let baca =
        fs::read_dir(dir).map_err(|e| format!("gagal membaca direktori {}: {e}", dir.display()))?;
    for item in baca {
        let entri =
            item.map_err(|e| format!("gagal membaca entri direktori {}: {e}", dir.display()))?;
        let path = entri.path();
        if path.is_dir() {
            kumpulkan_rs(&path, keluar)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            keluar.push(path);
        }
    }
    Ok(())
}

fn baca_daftar(path: &Path) -> Result<BTreeSet<String>, String> {
    let isi = fs::read_to_string(path)
        .map_err(|e| format!("gagal membaca daftar {}: {e}", path.display()))?;
    let mut set = BTreeSet::new();
    for raw in isi.lines() {
        let line = raw.trim();
        if !line.is_empty() && !line.starts_with('#') {
            set.insert(line.to_owned());
        }
    }
    Ok(set)
}

fn normalkan_rel(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn adalah_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut ditemukan = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                ditemukan = true;
            }
            Ok(())
        });
        ditemukan
    })
}

fn nama_tipe(ty: &Type) -> String {
    match ty {
        Type::Path(tp) => tp
            .path
            .segments
            .last()
            .map_or_else(|| "<tipe>".to_owned(), |s| s.ident.to_string()),
        _ => "<tipe>".to_owned(),
    }
}

fn tipe_memuat_tiket(ty: &Type) -> bool {
    match ty {
        Type::Path(tp) => tp.path.segments.iter().any(|s| s.ident == "TiketAksi"),
        Type::Reference(r) => tipe_memuat_tiket(&r.elem),
        _ => false,
    }
}

fn punya_param_tiket(sig: &syn::Signature) -> bool {
    sig.inputs.iter().any(|arg| match arg {
        syn::FnArg::Typed(pt) => tipe_memuat_tiket(&pt.ty),
        syn::FnArg::Receiver(_) => false,
    })
}

const BERKAS_OTORISASI: &str = "crates/ata-core/src/otorisasi.rs";

fn kembali_result_tiket(sig: &syn::Signature) -> bool {
    let syn::ReturnType::Type(_, ty) = &sig.output else {
        return false;
    };
    let Type::Path(tp) = ty.as_ref() else {
        return false;
    };
    let Some(seg) = tp.path.segments.last() else {
        return false;
    };
    if seg.ident != "Result" {
        return false;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return false;
    };
    let Some(syn::GenericArgument::Type(ok_ty)) = args.args.first() else {
        return false;
    };
    let Type::Path(ok_tp) = ok_ty else {
        return false;
    };
    let Some(ok_seg) = ok_tp.path.segments.last() else {
        return false;
    };
    ok_seg.ident == "TiketAksi" && matches!(ok_seg.arguments, syn::PathArguments::AngleBracketed(_))
}

fn adalah_sql_tulis(s: &str) -> bool {
    let up = s.to_ascii_uppercase();
    [
        "INSERT INTO",
        "UPDATE ",
        "DELETE FROM",
        "REPLACE INTO",
        "CREATE TABLE",
        "ALTER TABLE",
        "DROP TABLE",
    ]
    .iter()
    .any(|kw| up.contains(kw))
}

struct VisitorAnalisisBody {
    menulis_langsung: bool,
    panggilan: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for VisitorAnalisisBody {
    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        let nama = node.method.to_string();
        if matches!(nama.as_str(), "execute" | "execute_batch") {
            self.menulis_langsung = true;
        }
        self.panggilan.insert(nama);
        visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(ep) = node.func.as_ref()
            && let Some(seg) = ep.path.segments.last()
        {
            self.panggilan.insert(seg.ident.to_string());
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_expr_lit(&mut self, node: &'ast ExprLit) {
        if let Lit::Str(s) = &node.lit
            && adalah_sql_tulis(&s.value())
        {
            self.menulis_langsung = true;
        }
        visit::visit_expr_lit(self, node);
    }
}

fn kumpulkan_use_tree(prefix: &str, tree: &UseTree, out: &mut Vec<String>) {
    match tree {
        UseTree::Path(p) => {
            let next = if prefix.is_empty() {
                p.ident.to_string()
            } else {
                format!("{prefix}::{}", p.ident)
            };
            kumpulkan_use_tree(&next, &p.tree, out);
        }
        UseTree::Name(n) => {
            let item = if prefix.is_empty() {
                n.ident.to_string()
            } else {
                format!("{prefix}::{}", n.ident)
            };
            out.push(item);
        }
        UseTree::Rename(r) => {
            let item = if prefix.is_empty() {
                format!("{} as {}", r.ident, r.rename)
            } else {
                format!("{prefix}::{} as {}", r.ident, r.rename)
            };
            out.push(item);
        }
        UseTree::Glob(_) => {
            let item = if prefix.is_empty() {
                "*".to_owned()
            } else {
                format!("{prefix}::*")
            };
            out.push(item);
        }
        UseTree::Group(g) => {
            for t in &g.items {
                kumpulkan_use_tree(prefix, t, out);
            }
        }
    }
}

#[derive(Debug)]
struct ItemCore {
    rel: String,
    nama_kunci: String,
    nama_fn: String,
    ada_tiket: bool,
    kembali_result_tiket: bool,
    jenis: JenisCore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JenisCore {
    Fn,
    Reexport,
    Makro,
}

struct VisitorCore {
    rel: String,
    dalam_cfg_test: bool,
    impl_self: Option<String>,
    impl_trait: Option<String>,
    dalam_pub_trait: bool,
    items: Vec<ItemCore>,
    tes_names: BTreeSet<String>,
    direct_writers: BTreeSet<String>,
    call_graph: BTreeMap<String, BTreeSet<String>>,
}

impl VisitorCore {
    fn analisis_body(&mut self, nama_fn: &str, block: &syn::Block) {
        let mut vb = VisitorAnalisisBody {
            menulis_langsung: false,
            panggilan: BTreeSet::new(),
        };
        vb.visit_block(block);
        if vb.menulis_langsung {
            self.direct_writers.insert(nama_fn.to_owned());
        }
        self.call_graph
            .entry(nama_fn.to_owned())
            .or_default()
            .extend(vb.panggilan);
    }

    fn catat_fn(&mut self, ident: &syn::Ident, sig: &syn::Signature) {
        let nama_fn = ident.to_string();
        let nama_kunci = match (&self.impl_self, &self.impl_trait) {
            (Some(ty), Some(tr)) => format!("{ty}::{tr}::{nama_fn}"),
            (Some(ty), None) => format!("{ty}::{nama_fn}"),
            (None, _) => nama_fn.clone(),
        };
        self.items.push(ItemCore {
            rel: self.rel.clone(),
            nama_kunci,
            nama_fn,
            ada_tiket: punya_param_tiket(sig),
            kembali_result_tiket: kembali_result_tiket(sig),
            jenis: JenisCore::Fn,
        });
    }
}

impl<'ast> Visit<'ast> for VisitorCore {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if adalah_cfg_test(&node.attrs) {
            let lama = self.dalam_cfg_test;
            self.dalam_cfg_test = true;
            visit::visit_item_mod(self, node);
            self.dalam_cfg_test = lama;
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        let adalah_tes = node.attrs.iter().any(|a| a.path().is_ident("test"));
        if adalah_tes {
            self.tes_names.insert(node.sig.ident.to_string());
            return;
        }
        if self.dalam_cfg_test || adalah_cfg_test(&node.attrs) {
            return;
        }
        self.analisis_body(&node.sig.ident.to_string(), &node.block);
        if matches!(node.vis, Visibility::Public(_)) {
            self.catat_fn(&node.sig.ident, &node.sig);
        }
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if self.dalam_cfg_test || adalah_cfg_test(&node.attrs) {
            return;
        }
        let lama_self = self.impl_self.replace(nama_tipe(&node.self_ty));
        let nama_tr = node
            .trait_
            .as_ref()
            .and_then(|(_, p, _)| p.segments.last())
            .map(|s| s.ident.to_string());
        let lama_trait = std::mem::replace(&mut self.impl_trait, nama_tr);
        visit::visit_item_impl(self, node);
        self.impl_self = lama_self;
        self.impl_trait = lama_trait;
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if self.dalam_cfg_test || adalah_cfg_test(&node.attrs) {
            return;
        }
        self.analisis_body(&node.sig.ident.to_string(), &node.block);
        if self.impl_trait.is_some() || matches!(node.vis, Visibility::Public(_)) {
            self.catat_fn(&node.sig.ident, &node.sig);
        }
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        if self.dalam_cfg_test || adalah_cfg_test(&node.attrs) {
            return;
        }
        let lama_self = self.impl_self.replace(node.ident.to_string());
        let lama_trait = self.dalam_pub_trait;
        self.dalam_pub_trait = matches!(node.vis, Visibility::Public(_));
        visit::visit_item_trait(self, node);
        self.impl_self = lama_self;
        self.dalam_pub_trait = lama_trait;
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if self.dalam_cfg_test || adalah_cfg_test(&node.attrs) || !self.dalam_pub_trait {
            return;
        }
        self.catat_fn(&node.sig.ident, &node.sig);
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        if self.dalam_cfg_test || adalah_cfg_test(&node.attrs) {
            return;
        }
        if matches!(node.vis, Visibility::Public(_)) {
            let mut jalur = Vec::new();
            kumpulkan_use_tree("", &node.tree, &mut jalur);
            for j in jalur {
                self.items.push(ItemCore {
                    rel: self.rel.clone(),
                    nama_kunci: j.clone(),
                    nama_fn: j,
                    ada_tiket: false,
                    kembali_result_tiket: false,
                    jenis: JenisCore::Reexport,
                });
            }
        }
    }

    fn visit_item_macro(&mut self, node: &'ast syn::ItemMacro) {
        if self.dalam_cfg_test || adalah_cfg_test(&node.attrs) {
            return;
        }
        let nama = node
            .ident
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| macro_path_name(&node.mac));
        self.items.push(ItemCore {
            rel: self.rel.clone(),
            nama_kunci: nama.clone(),
            nama_fn: nama,
            ada_tiket: false,
            kembali_result_tiket: false,
            jenis: JenisCore::Makro,
        });
    }

    fn visit_item(&mut self, node: &'ast Item) {
        visit::visit_item(self, node);
    }
}

fn macro_path_name(mac: &Macro) -> String {
    mac.path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn hitung_penulis_transitif(
    direct: &BTreeSet<String>,
    call_graph: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut writers = direct.clone();
    loop {
        let mut berubah = false;
        for (fn_name, calls) in call_graph {
            if !writers.contains(fn_name) && calls.iter().any(|c| writers.contains(c)) {
                writers.insert(fn_name.clone());
                berubah = true;
            }
        }
        if !berubah {
            break;
        }
    }
    writers
}

fn kumpulkan_nama_tes(dir_tests: &Path, keluar: &mut BTreeSet<String>) -> Result<(), String> {
    if !dir_tests.is_dir() {
        return Ok(());
    }
    let mut files = Vec::new();
    kumpulkan_rs(dir_tests, &mut files)?;
    files.sort();
    for p in files {
        let isi = fs::read_to_string(&p)
            .map_err(|e| format!("gagal membaca tes {}: {e}", p.display()))?;
        let ast = syn::parse_file(&isi)
            .map_err(|e| format!("gagal mem-parse tes {}: {e}", p.display()))?;
        let mut v = VisitorTes {
            names: BTreeSet::new(),
        };
        v.visit_file(&ast);
        keluar.extend(v.names);
    }
    Ok(())
}

struct VisitorTes {
    names: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for VisitorTes {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if node.attrs.iter().any(|a| a.path().is_ident("test")) {
            self.names.insert(node.sig.ident.to_string());
        }
        visit::visit_item_fn(self, node);
    }
}

fn jalankan_core(
    dir_src: &Path,
    dir_tests: &Path,
    file_izin: &Path,
    file_utang: &Path,
    cetak: bool,
) -> Result<(), String> {
    let mut files = Vec::new();
    kumpulkan_rs(dir_src, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!("tidak ada berkas .rs di {}", dir_src.display()));
    }

    let mut tes_names = BTreeSet::new();
    kumpulkan_nama_tes(dir_tests, &mut tes_names)?;

    let mut semua = Vec::new();
    let mut direct_writers = BTreeSet::new();
    let mut call_graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for p in files {
        let isi =
            fs::read_to_string(&p).map_err(|e| format!("gagal membaca {}: {e}", p.display()))?;
        let ast =
            syn::parse_file(&isi).map_err(|e| format!("gagal mem-parse {}: {e}", p.display()))?;
        let mut v = VisitorCore {
            rel: normalkan_rel(&p),
            dalam_cfg_test: false,
            impl_self: None,
            impl_trait: None,
            dalam_pub_trait: false,
            items: Vec::new(),
            tes_names: BTreeSet::new(),
            direct_writers: BTreeSet::new(),
            call_graph: BTreeMap::new(),
        };
        v.visit_file(&ast);
        tes_names.extend(v.tes_names);
        direct_writers.extend(v.direct_writers);
        for (k, vs) in v.call_graph {
            call_graph.entry(k).or_default().extend(vs);
        }
        semua.extend(v.items);
    }

    let penulis_db = hitung_penulis_transitif(&direct_writers, &call_graph);

    let jumlah_fn = semua.iter().filter(|i| i.jenis == JenisCore::Fn).count();
    if jumlah_fn == 0 {
        return Err("daftar fungsi publik ata-core kosong (gagal keras)".to_owned());
    }

    if cetak {
        let mut unik = BTreeSet::new();
        for item in &semua {
            let label = match item.jenis {
                JenisCore::Fn => {
                    let kelas = if penulis_db.contains(&item.nama_fn) {
                        "TULIS"
                    } else {
                        "BACA"
                    };
                    format!("{kelas}:{}:{}", item.rel, item.nama_kunci)
                }
                JenisCore::Reexport => format!("REEXPORT:{}:{}", item.rel, item.nama_kunci),
                JenisCore::Makro => format!("MAKRO:{}:{}", item.rel, item.nama_kunci),
            };
            unik.insert(label);
        }
        for line in unik {
            println!("{line}");
        }
        return Ok(());
    }

    let daftar = baca_daftar(file_izin)?;
    let daftar_utang = baca_daftar(file_utang)?;
    let mut pelanggaran = Vec::new();
    for entry in &daftar {
        if let Some(sisa) = entry.strip_prefix("PENERBIT-TIKET:")
            && !sisa.starts_with(&format!("{BERKAS_OTORISASI}:"))
        {
            pelanggaran.push(format!(
                "PENERBIT-TIKET-BERKAS-SALAH:{sisa} (PENERBIT-TIKET hanya boleh di {BERKAS_OTORISASI})"
            ));
        }
    }
    for item in semua {
        match item.jenis {
            JenisCore::Fn => {
                let k_baca = format!("BACA:{}:{}", item.rel, item.nama_kunci);
                let k_tulis = format!("TULIS:{}:{}", item.rel, item.nama_kunci);
                let k_penerbit = format!("PENERBIT-TIKET:{}:{}", item.rel, item.nama_kunci);
                let ada_baca = daftar.contains(&k_baca);
                let ada_tulis = daftar.contains(&k_tulis);
                let ada_penerbit = daftar.contains(&k_penerbit);
                if ada_penerbit {
                    if item.rel != BERKAS_OTORISASI {
                        pelanggaran.push(format!(
                            "PENERBIT-TIKET-BERKAS-SALAH:{}:{} (hanya boleh di {BERKAS_OTORISASI})",
                            item.rel, item.nama_kunci
                        ));
                    } else if !item.kembali_result_tiket {
                        pelanggaran.push(format!(
                            "PENERBIT-TIKET-HASIL-SALAH:{}:{} (wajib mengembalikan Result<TiketAksi<...>, ...>)",
                            item.rel, item.nama_kunci
                        ));
                    } else if !tes_names.iter().any(|t| t.contains(&item.nama_fn)) {
                        pelanggaran.push(format!(
                            "PENERBIT-TIKET-TANPA-TES:{}:{} (wajib ada #[test] menyebut '{}')",
                            item.rel, item.nama_kunci, item.nama_fn
                        ));
                    }
                } else if !ada_baca && !ada_tulis {
                    pelanggaran.push(format!(
                        "CORE-BELUM-TERDAFTAR:{}:{} (wajib didaftarkan sebagai BACA atau TULIS)",
                        item.rel, item.nama_kunci
                    ));
                } else if ada_baca && penulis_db.contains(&item.nama_fn) {
                    pelanggaran.push(format!(
                        "CORE-BACA-MENULIS-DB:{}:{} (ditandai BACA tetapi menulis DB langsung/transitif; wajib TULIS)",
                        item.rel, item.nama_kunci
                    ));
                } else if ada_tulis
                    && !item.ada_tiket
                    && !daftar_utang
                        .contains(&format!("UTANG-TIKET:{}:{}", item.rel, item.nama_kunci))
                {
                    pelanggaran.push(format!(
                        "CORE-TULIS-TANPA-TIKET:{}:{} (fungsi TULIS baru wajib menerima TiketAksi<...>)",
                        item.rel, item.nama_kunci
                    ));
                } else if ada_tulis
                    && item.ada_tiket
                    && !tes_names.iter().any(|t| t.contains(&item.nama_fn))
                {
                    pelanggaran.push(format!(
                        "CORE-TULIS-TANPA-TES:{}:{} (wajib ada #[test] menyebut '{}')",
                        item.rel, item.nama_kunci, item.nama_fn
                    ));
                }
            }
            JenisCore::Reexport => {
                let key = format!("REEXPORT:{}:{}", item.rel, item.nama_kunci);
                if !daftar.contains(&key) {
                    pelanggaran.push(format!(
                        "{key} (pub use baru tidak diizinkan tanpa persetujuan)"
                    ));
                }
            }
            JenisCore::Makro => {
                let key = format!("MAKRO:{}:{}", item.rel, item.nama_kunci);
                if !daftar.contains(&key) {
                    pelanggaran.push(format!(
                        "{key} (makro tingkat item dapat membangkitkan fungsi tanpa terdeteksi; wajib terdaftar)"
                    ));
                }
            }
        }
    }

    if !pelanggaran.is_empty() {
        for p in pelanggaran {
            eprintln!("GAGAL [{p}]");
        }
        return Err("ditemukan pelanggaran AST ata-core".to_owned());
    }
    println!(
        "OK: ata-cek-ast core lulus ({jumlah_fn} fungsi/metode publik termasuk impl trait diperiksa)."
    );
    Ok(())
}

struct VisitorServer {
    rel: String,
    dalam_cfg_test: bool,
    routes: Vec<String>,
}

fn arg_pertama_teks(args: &syn::punctuated::Punctuated<Expr, syn::Token![,]>) -> String {
    if let Some(Expr::Lit(ExprLit {
        lit: Lit::Str(s), ..
    })) = args.first()
    {
        return s.value();
    }
    "<dinamis>".to_owned()
}

impl<'ast> Visit<'ast> for VisitorServer {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if adalah_cfg_test(&node.attrs) {
            let lama = self.dalam_cfg_test;
            self.dalam_cfg_test = true;
            visit::visit_item_mod(self, node);
            self.dalam_cfg_test = lama;
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if self.dalam_cfg_test
            || adalah_cfg_test(&node.attrs)
            || node.attrs.iter().any(|a| a.path().is_ident("test"))
        {
            return;
        }
        visit::visit_item_fn(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if !self.dalam_cfg_test {
            let nama = node.method.to_string();
            if METODE_ROUTE_SERVER.contains(&nama.as_str()) {
                let target = arg_pertama_teks(&node.args);
                self.routes
                    .push(format!("PINTU-SERVER:{}:{nama}:{target}", self.rel));
            }
        }
        visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if !self.dalam_cfg_test
            && let Expr::Path(ep) = node.func.as_ref()
            && let Some(seg) = ep.path.segments.last()
        {
            let nama = seg.ident.to_string();
            if METODE_ROUTE_SERVER.contains(&nama.as_str()) {
                let target = arg_pertama_teks(&node.args);
                self.routes
                    .push(format!("PINTU-SERVER:{}:{nama}:{target}", self.rel));
            }
        }
        visit::visit_expr_call(self, node);
    }
}

fn jalankan_server(dir_src: &Path, file_daftar: &Path, cetak: bool) -> Result<(), String> {
    let mut files = Vec::new();
    kumpulkan_rs(dir_src, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!("tidak ada berkas .rs di {}", dir_src.display()));
    }

    let mut routes = Vec::new();
    for p in files {
        let isi =
            fs::read_to_string(&p).map_err(|e| format!("gagal membaca {}: {e}", p.display()))?;
        let ast =
            syn::parse_file(&isi).map_err(|e| format!("gagal mem-parse {}: {e}", p.display()))?;
        let mut v = VisitorServer {
            rel: normalkan_rel(&p),
            dalam_cfg_test: false,
            routes: Vec::new(),
        };
        v.visit_file(&ast);
        routes.extend(v.routes);
    }

    if routes.is_empty() {
        return Err("daftar route HTTP server kosong (gagal keras)".to_owned());
    }

    if cetak {
        let unik: BTreeSet<String> = routes.into_iter().collect();
        for r in unik {
            println!("{r}");
        }
        return Ok(());
    }

    let daftar = baca_daftar(file_daftar)?;
    let mut pelanggaran = Vec::new();
    for r in &routes {
        if !daftar.contains(r) {
            pelanggaran.push(r.clone());
        }
    }
    if !pelanggaran.is_empty() {
        for p in pelanggaran {
            eprintln!("GAGAL [PINTU-SERVER]: {p} (alamat server baru belum terdaftar)");
        }
        return Err("ditemukan alamat/route server baru yang belum terdaftar".to_owned());
    }
    println!(
        "OK: ata-cek-ast server lulus ({} route diperiksa).",
        routes.len()
    );
    Ok(())
}

fn ekstrak_nilai_kutip(line: &str, prefix: &str) -> Option<String> {
    let rest = line.strip_prefix(prefix)?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn jalankan_ffi_exports(
    file_pipeline: &Path,
    file_daftar: &Path,
    cetak: bool,
) -> Result<(), String> {
    let isi = fs::read_to_string(file_pipeline).map_err(|e| {
        format!(
            "gagal membaca output UniFFI pipeline {}: {e}",
            file_pipeline.display()
        )
    })?;
    let mut ekspor = BTreeSet::new();
    let mut jenis_aktif: Option<&'static str> = None;
    let mut nama_aktif: Option<String> = None;
    let mut tunggu_self_type = false;

    for raw in isi.lines() {
        let line = raw.trim();
        if line == "Function {" {
            jenis_aktif = Some("fn");
            nama_aktif = None;
            tunggu_self_type = false;
            continue;
        }
        if line == "Method {" {
            jenis_aktif = Some("method");
            nama_aktif = None;
            tunggu_self_type = false;
            continue;
        }
        if line == "Constructor {" {
            jenis_aktif = Some("ctor");
            nama_aktif = None;
            tunggu_self_type = false;
            continue;
        }
        if let Some(jenis) = jenis_aktif {
            if nama_aktif.is_none()
                && let Some(nama) = ekstrak_nilai_kutip(line, "name: \"")
            {
                if jenis == "fn" {
                    ekspor.insert(format!("PINTU-FFI:fn:{nama}"));
                    jenis_aktif = None;
                } else {
                    nama_aktif = Some(nama);
                }
                continue;
            }
            if line == "self_type: TypeNode {" {
                tunggu_self_type = true;
                continue;
            }
            if tunggu_self_type
                && let Some(obj) = ekstrak_nilai_kutip(line, "type_name: \"")
                && let Some(nama) = nama_aktif.take()
            {
                ekspor.insert(format!("PINTU-FFI:{jenis}:{obj}::{nama}"));
                jenis_aktif = None;
                tunggu_self_type = false;
            }
        }
    }

    if ekspor.is_empty() {
        return Err(format!(
            "daftar ekspor UniFFI kosong dari {} (gagal keras)",
            file_pipeline.display()
        ));
    }

    if cetak {
        for e in ekspor {
            println!("{e}");
        }
        return Ok(());
    }

    let daftar = baca_daftar(file_daftar)?;
    let mut pelanggaran = Vec::new();
    for e in &ekspor {
        if !daftar.contains(e) {
            pelanggaran.push(e.clone());
        }
    }
    if !pelanggaran.is_empty() {
        for p in pelanggaran {
            eprintln!("GAGAL [PINTU-FFI]: {p} (ekspor UniFFI nyata belum terdaftar)");
        }
        return Err("ditemukan pintu ekspor UniFFI baru di luar daftar".to_owned());
    }
    println!(
        "OK: ata-cek-ast ffi-exports lulus ({} pintu UniFFI nyata diperiksa).",
        ekspor.len()
    );
    Ok(())
}

fn punya_no_mangle(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if attr.path().is_ident("no_mangle") {
            return true;
        }
        if attr.path().is_ident("unsafe") {
            let mut ya = false;
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("no_mangle") {
                    ya = true;
                }
                Ok(())
            });
            return ya;
        }
        false
    })
}

fn abi_berbahaya(abi: &Option<Abi>) -> bool {
    abi.is_some()
}

struct VisitorAbi {
    rel: String,
    temuan: Vec<String>,
}

impl<'ast> Visit<'ast> for VisitorAbi {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if punya_no_mangle(&node.attrs) {
            self.temuan
                .push(format!("NO-MANGLE:{}:{}", self.rel, node.sig.ident));
        }
        if abi_berbahaya(&node.sig.abi) {
            self.temuan
                .push(format!("EXTERN-C:{}:{}", self.rel, node.sig.ident));
        }
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if punya_no_mangle(&node.attrs) {
            self.temuan
                .push(format!("NO-MANGLE:{}:{}", self.rel, node.sig.ident));
        }
        if abi_berbahaya(&node.sig.abi) {
            self.temuan
                .push(format!("EXTERN-C:{}:{}", self.rel, node.sig.ident));
        }
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_item_foreign_mod(&mut self, node: &'ast ItemForeignMod) {
        self.temuan
            .push(format!("EXTERN-C:{}:foreign_mod", self.rel));
        visit::visit_item_foreign_mod(self, node);
    }

    fn visit_type_bare_fn(&mut self, node: &'ast TypeBareFn) {
        if abi_berbahaya(&node.abi) {
            self.temuan.push(format!("EXTERN-C:{}:bare_fn", self.rel));
        }
        visit::visit_type_bare_fn(self, node);
    }
}

fn jalankan_abi(root_repo: &Path) -> Result<(), String> {
    let crates_dir = root_repo.join("crates");
    let mut files = Vec::new();
    kumpulkan_rs(&crates_dir, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!("tidak ada berkas .rs di {}", crates_dir.display()));
    }

    let mut temuan = Vec::new();
    for p in files {
        let isi =
            fs::read_to_string(&p).map_err(|e| format!("gagal membaca {}: {e}", p.display()))?;
        let ast =
            syn::parse_file(&isi).map_err(|e| format!("gagal mem-parse {}: {e}", p.display()))?;
        let rel = p
            .strip_prefix(root_repo)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        let mut v = VisitorAbi {
            rel,
            temuan: Vec::new(),
        };
        v.visit_file(&ast);
        temuan.extend(v.temuan);
    }

    if !temuan.is_empty() {
        for t in temuan {
            eprintln!("GAGAL [{t}] (atribut no_mangle / extern \"C\" baru dilarang)");
        }
        return Err("ditemukan no_mangle atau extern \"C\" baru".to_owned());
    }
    println!("OK: ata-cek-ast abi lulus (tidak ada no_mangle / extern \"C\").");
    Ok(())
}

fn jalankan_crates(root_repo: &Path, file_conf: &Path) -> Result<(), String> {
    let conf = fs::read_to_string(file_conf)
        .map_err(|e| format!("gagal membaca {}: {e}", file_conf.display()))?;
    let mut izin: BTreeSet<String> = BTreeSet::new();
    for raw in conf.lines() {
        let line = raw.trim();
        if let Some(nilai) = line.strip_prefix("crate_izin=") {
            for item in nilai.split_whitespace() {
                izin.insert(item.to_owned());
            }
        }
    }
    if izin.is_empty() {
        return Err("crate_izin kosong di ui-target.conf (gagal keras)".to_owned());
    }

    let crates_dir = root_repo.join("crates");
    let mut pelanggaran = Vec::new();
    if crates_dir.is_dir() {
        for entri in fs::read_dir(&crates_dir)
            .map_err(|e| format!("gagal membaca {}: {e}", crates_dir.display()))?
        {
            let e = entri.map_err(|err| format!("gagal membaca entri crates/: {err}"))?;
            let p = e.path();
            if p.is_dir() {
                let nama = e.file_name().to_string_lossy().into_owned();
                if !izin.contains(&nama) {
                    pelanggaran.push(format!("CRATE-BARU:crates/{nama}"));
                }
            }
        }
    }

    let cargo_toml = root_repo.join("Cargo.toml");
    let isi_toml = fs::read_to_string(&cargo_toml)
        .map_err(|e| format!("gagal membaca {}: {e}", cargo_toml.display()))?;
    for raw in isi_toml.lines() {
        let line = raw.trim();
        if line.starts_with("members") {
            let mut sisa = line;
            while let Some(a) = sisa.find('"') {
                let after = &sisa[a + 1..];
                if let Some(b) = after.find('"') {
                    let member = &after[..b];
                    let nama = member.rsplit('/').next().unwrap_or(member);
                    if !izin.contains(nama) {
                        pelanggaran.push(format!("WORKSPACE-MEMBER-BARU:{member}"));
                    }
                    sisa = &after[b + 1..];
                } else {
                    break;
                }
            }
        }
    }

    if !pelanggaran.is_empty() {
        for p in pelanggaran {
            eprintln!("GAGAL [{p}] (crate baru belum terdaftar di crate_izin)");
        }
        return Err("ditemukan crate baru yang belum terdaftar".to_owned());
    }
    println!(
        "OK: ata-cek-ast crates lulus ({} crate diizinkan).",
        izin.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buat_dir_uji(nama: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ata-cek-ast-{nama}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/ata-core/src")).unwrap();
        fs::create_dir_all(dir.join("crates/ata-core/tests")).unwrap();
        dir
    }

    fn jalankan_core_rel(dir: &Path, isi_izin: &str, isi_utang: &str) -> Result<(), String> {
        let izin = dir.join("izin.txt");
        let utang = dir.join("utang.txt");
        fs::write(&izin, isi_izin).unwrap();
        fs::write(&utang, isi_utang).unwrap();

        let dir_src = dir.join("crates/ata-core/src");
        let dir_tests = dir.join("crates/ata-core/tests");
        let mut files = Vec::new();
        kumpulkan_rs(&dir_src, &mut files)?;
        let mut tes_names = BTreeSet::new();
        kumpulkan_nama_tes(&dir_tests, &mut tes_names)?;

        let mut semua = Vec::new();
        let mut direct_writers = BTreeSet::new();
        let mut call_graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let prefix = dir.to_string_lossy().replace('\\', "/");

        for p in files {
            let isi = fs::read_to_string(&p).unwrap();
            let ast = syn::parse_file(&isi).unwrap();
            let rel = normalkan_rel(&p)
                .trim_start_matches(&prefix)
                .trim_start_matches('/')
                .to_owned();
            let mut v = VisitorCore {
                rel,
                dalam_cfg_test: false,
                impl_self: None,
                impl_trait: None,
                dalam_pub_trait: false,
                items: Vec::new(),
                tes_names: BTreeSet::new(),
                direct_writers: BTreeSet::new(),
                call_graph: BTreeMap::new(),
            };
            v.visit_file(&ast);
            tes_names.extend(v.tes_names);
            direct_writers.extend(v.direct_writers);
            for (k, vs) in v.call_graph {
                call_graph.entry(k).or_default().extend(vs);
            }
            semua.extend(v.items);
        }
        let penulis_db = hitung_penulis_transitif(&direct_writers, &call_graph);
        let daftar = baca_daftar(&izin)?;
        let daftar_utang = baca_daftar(&utang)?;
        let mut pelanggaran = Vec::new();

        for entry in &daftar {
            if let Some(sisa) = entry.strip_prefix("PENERBIT-TIKET:")
                && !sisa.starts_with(&format!("{BERKAS_OTORISASI}:"))
            {
                pelanggaran.push(format!("PENERBIT-TIKET-BERKAS-SALAH:{sisa}"));
            }
        }
        for item in semua {
            if item.jenis == JenisCore::Fn {
                let k_baca = format!("BACA:{}:{}", item.rel, item.nama_kunci);
                let k_tulis = format!("TULIS:{}:{}", item.rel, item.nama_kunci);
                let k_penerbit = format!("PENERBIT-TIKET:{}:{}", item.rel, item.nama_kunci);
                if daftar.contains(&k_penerbit) {
                    if item.rel != BERKAS_OTORISASI {
                        pelanggaran.push(format!(
                            "PENERBIT-TIKET-BERKAS-SALAH:{}:{}",
                            item.rel, item.nama_kunci
                        ));
                    } else if !item.kembali_result_tiket {
                        pelanggaran.push(format!(
                            "PENERBIT-TIKET-HASIL-SALAH:{}:{}",
                            item.rel, item.nama_kunci
                        ));
                    } else if !tes_names.iter().any(|t| t.contains(&item.nama_fn)) {
                        pelanggaran.push(format!(
                            "PENERBIT-TIKET-TANPA-TES:{}:{}",
                            item.rel, item.nama_kunci
                        ));
                    }
                } else if !daftar.contains(&k_baca) && !daftar.contains(&k_tulis) {
                    pelanggaran.push(format!(
                        "CORE-BELUM-TERDAFTAR:{}:{}",
                        item.rel, item.nama_kunci
                    ));
                } else if daftar.contains(&k_baca) && penulis_db.contains(&item.nama_fn) {
                    pelanggaran.push(format!(
                        "CORE-BACA-MENULIS-DB:{}:{}",
                        item.rel, item.nama_kunci
                    ));
                } else if daftar.contains(&k_tulis)
                    && !item.ada_tiket
                    && !daftar_utang
                        .contains(&format!("UTANG-TIKET:{}:{}", item.rel, item.nama_kunci))
                {
                    pelanggaran.push(format!(
                        "CORE-TULIS-TANPA-TIKET:{}:{}",
                        item.rel, item.nama_kunci
                    ));
                }
            }
        }
        if pelanggaran.is_empty() {
            Ok(())
        } else {
            Err(pelanggaran.join("\n"))
        }
    }

    #[test]
    fn penerbit_tiket_di_berkas_lain_ditolak() {
        let dir = buat_dir_uji("berkas-lain");
        fs::write(
            dir.join("crates/ata-core/src/jahat.rs"),
            "pub fn terbitkan_palsu() -> Result<TiketAksi<TambahBarang>, ()> { todo!() }\n#[cfg(test)] mod tests { #[test] fn uji_terbitkan_palsu() {} }\n",
        )
        .unwrap();
        let err = jalankan_core_rel(
            &dir,
            "PENERBIT-TIKET:crates/ata-core/src/jahat.rs:terbitkan_palsu\n",
            "",
        )
        .unwrap_err();
        let _ = fs::remove_dir_all(&dir);
        assert!(err.contains("PENERBIT-TIKET-BERKAS-SALAH"), "err={err}");
    }

    #[test]
    fn penerbit_tiket_hasil_bukan_tiket_aksi_ditolak() {
        let dir = buat_dir_uji("hasil-salah");
        fs::write(
            dir.join("crates/ata-core/src/otorisasi.rs"),
            "pub fn terbitkan_aneh() -> Result<String, ()> { todo!() }\n#[cfg(test)] mod tests { #[test] fn uji_terbitkan_aneh() {} }\n",
        )
        .unwrap();
        let err = jalankan_core_rel(
            &dir,
            "PENERBIT-TIKET:crates/ata-core/src/otorisasi.rs:terbitkan_aneh\n",
            "",
        )
        .unwrap_err();
        let _ = fs::remove_dir_all(&dir);
        assert!(err.contains("PENERBIT-TIKET-HASIL-SALAH"), "err={err}");
    }

    #[test]
    fn penerbit_tiket_tanpa_tes_ditolak() {
        let dir = buat_dir_uji("tanpa-tes");
        fs::write(
            dir.join("crates/ata-core/src/otorisasi.rs"),
            "pub fn terbitkan_sah() -> Result<TiketAksi<TambahBarang>, ()> { todo!() }\n",
        )
        .unwrap();
        let err = jalankan_core_rel(
            &dir,
            "PENERBIT-TIKET:crates/ata-core/src/otorisasi.rs:terbitkan_sah\n",
            "",
        )
        .unwrap_err();
        let _ = fs::remove_dir_all(&dir);
        assert!(err.contains("PENERBIT-TIKET-TANPA-TES"), "err={err}");
    }

    #[test]
    fn penerbit_tiket_di_otorisasi_dengan_result_tiket_aksi_lulus() {
        let dir = buat_dir_uji("sah");
        fs::write(
            dir.join("crates/ata-core/src/otorisasi.rs"),
            "pub fn terbitkan_sah() -> Result<TiketAksi<TambahBarang>, ()> { todo!() }\n#[cfg(test)] mod tests { #[test] fn uji_terbitkan_sah() {} }\n",
        )
        .unwrap();
        let res = jalankan_core_rel(
            &dir,
            "PENERBIT-TIKET:crates/ata-core/src/otorisasi.rs:terbitkan_sah\n",
            "",
        );
        let _ = fs::remove_dir_all(&dir);
        assert!(res.is_ok(), "hasil={res:?}");
    }

    #[test]
    fn penerbit_tiket_tidak_terdaftar_ditolak() {
        let dir = buat_dir_uji("tidak-terdaftar");
        fs::write(
            dir.join("crates/ata-core/src/otorisasi.rs"),
            "pub fn terbitkan_liar() -> Result<TiketAksi<TambahBarang>, ()> { todo!() }\n#[cfg(test)] mod tests { #[test] fn uji_terbitkan_liar() {} }\n",
        )
        .unwrap();
        let err = jalankan_core_rel(&dir, "", "").unwrap_err();
        let _ = fs::remove_dir_all(&dir);
        assert!(err.contains("CORE-BELUM-TERDAFTAR"), "err={err}");
    }
}
