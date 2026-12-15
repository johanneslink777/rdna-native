#[path = "src/brand.rs"]
mod brand;
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/brand.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let sizes = [16usize, 32, 48, 64, 128, 256];
    let mut icon = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut data = vec![];
    for n in sizes {
        let size = n * n * 4;
        let mask = n.div_ceil(32) * 4 * n;
        icon.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        icon.extend(((40 + size + mask) as u32).to_le_bytes());
        icon.extend(((6 + 16 * sizes.len() + data.len()) as u32).to_le_bytes());
        for v in [
            40,
            n as u32,
            2 * n as u32,
            0x00200001,
            0,
            size as u32,
            0,
            0,
            0,
            0,
        ] {
            data.extend(v.to_le_bytes());
        }
        for row in brand::pixels(n).chunks_exact(n * 4).rev() {
            for rgba in row.chunks_exact(4) {
                data.extend([rgba[2], rgba[1], rgba[0], rgba[3]]);
            }
        }
        data.resize(data.len() + mask, 0);
    }
    icon.extend(data);
    fs::write(out.join("native.ico"), icon).unwrap();
    fs::write(out.join("native.rc"), "1 ICON \"native.ico\"\n").unwrap();
    let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap()).join("Windows Kits/10/bin");
    let rc = fs::read_dir(sdk)
        .into_iter()
        .flatten()
        .flatten()
        .map(|d| d.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    assert!(
        Command::new(rc)
            .current_dir(&out)
            .args(["/nologo", "native.rc"])
            .status()
            .expect("Windows SDK resource compiler")
            .success()
    );
    println!("cargo:rustc-link-arg={}", out.join("native.res").display());
}
