use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=TDLIB_LIB_DIR");
    println!("cargo:rerun-if-env-changed=LOCALEDIR");

    let locale_dir = env::var_os("LOCALEDIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets manifest dir"))
                .join("po/locale")
        });
    println!(
        "cargo:rustc-env=ADWAGRAM_LOCALEDIR={}",
        locale_dir.display()
    );

    if let Some(lib_dir) = env::var_os("TDLIB_LIB_DIR") {
        let lib_dir = PathBuf::from(lib_dir);
        println!("cargo:rustc-link-search=native={}", lib_dir.display());
        if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());
        }
    }

    println!("cargo:rustc-link-lib=tdjson");
}
