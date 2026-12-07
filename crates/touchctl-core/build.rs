fn main() {
    // OpenH264's build script links libstdc++. Rust's linker does not search
    // the GCC directory unless we add it. Windows uses the MSVC runtime.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let Ok(out) = std::process::Command::new("gcc")
        .arg("-print-file-name=libstdc++.so")
        .output()
    else {
        return;
    };
    let path = String::from_utf8_lossy(&out.stdout);
    let path = path.trim();
    if path.is_empty() || path == "libstdc++.so" {
        return;
    }
    if let Some(dir) = std::path::Path::new(path).parent() {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
}
