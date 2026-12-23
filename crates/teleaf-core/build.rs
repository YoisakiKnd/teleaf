fn link_ios_tdlib() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios")
        || std::env::var_os("CARGO_FEATURE_TDLIB_STATIC").is_none()
    {
        return;
    }
    let keys = ["TELEAF_TDLIB_IOS_LIB_DIR", "TDLIB_LIB_DIR"];
    for key in keys {
        println!("cargo:rerun-if-env-changed={key}");
    }
    // The selected XCFramework slice combines TDLib's internal archives.
    // Metadata-only checks and embedding hosts can supply symbols at final link.
    let Some(dir) = keys
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|p| !p.is_empty())
    else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    println!("cargo:rustc-link-search=native={}", dir.display());
    for lib in ["tdjson", "ssl", "crypto", "z"] {
        println!("cargo:rerun-if-changed={}/lib{lib}.a", dir.display());
        println!("cargo:rustc-link-lib=static={lib}");
    }
    println!("cargo:rustc-link-lib=c++");
    println!("cargo:rustc-link-lib=framework=Security");
    println!("cargo:rustc-link-lib=framework=SystemConfiguration");
}

fn main() {
    link_ios_tdlib();
    println!("cargo:rerun-if-env-changed=TELEAF_APP_API_ID");
    println!("cargo:rerun-if-env-changed=TELEAF_APP_API_HASH");
    let id = std::env::var("TELEAF_APP_API_ID").unwrap_or_default();
    let hash = std::env::var("TELEAF_APP_API_HASH").unwrap_or_default();
    let id = id.trim();
    let hash = hash.trim();
    if id.is_empty() && hash.is_empty() {
        return;
    }
    assert!(
        id.parse::<i32>().is_ok_and(|id| id > 0)
            && hash.len() == 32
            && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "TELEAF_APP_API_ID / TELEAF_APP_API_HASH must be a complete valid application credential pair"
    );
    println!("cargo:rustc-env=TELEAF_APP_API_ID={id}");
    println!("cargo:rustc-env=TELEAF_APP_API_HASH={hash}");
}
