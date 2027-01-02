use flate2::{write::ZlibEncoder, Compression};
use sha2::{Digest, Sha256};
use std::{env, fs, io::Write, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=LXSEEK_BUNDLE_DIR");
    let dir = PathBuf::from(
        env::var_os("LXSEEK_BUNDLE_DIR")
            .expect("set LXSEEK_BUNDLE_DIR to the verified Windows portable folder"),
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut code = String::from("static FILES: &[Asset] = &[\n");
    let mut identity = Sha256::new();
    for name in [
        "lxseek-desktop.exe",
        "lxseek.exe",
        "lxseek-cli.exe",
        "wintun.dll",
        "Country.mmdb",
        "geosite.dat",
        "LICENSE",
        "LICENSE.wintun.txt",
        "MEOW-LICENSE",
        "NOTICE",
        "README.txt",
        "BUILD-MANIFEST.json",
    ] {
        let path = dir.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let raw = fs::read(&path).expect("incomplete Windows bundle");
        assert!(!raw.is_empty());
        let digest = Sha256::digest(&raw);
        identity.update(name);
        identity.update(digest);
        let mut encoded = ZlibEncoder::new(Vec::new(), Compression::default());
        encoded.write_all(&raw).unwrap();
        fs::write(out.join(name), encoded.finish().unwrap()).unwrap();
        code.push_str(&format!("Asset {{ name: {name:?}, size: {}, digest: {:?}, compressed: include_bytes!({name:?}) }},\n",raw.len(),digest.as_slice()));
    }
    code.push_str(&format!(
        "];\nconst ID: &str = \"{:x}\";\n",
        identity.finalize()
    ));
    fs::write(out.join("assets.rs"), code).unwrap();
}
