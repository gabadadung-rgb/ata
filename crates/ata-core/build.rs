//! Skrip build untuk menghasilkan kode Rust dari skema Protobuf `proto/perintah.proto`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto/perintah.proto");
    println!("cargo:rerun-if-changed=proto/unduh.proto");
    prost_build::compile_protos(&["proto/perintah.proto", "proto/unduh.proto"], &["proto"])?;
    Ok(())
}
