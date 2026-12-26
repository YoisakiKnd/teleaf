use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=icons/teleaf.ico");
    println!("cargo:rerun-if-changed=icons/teleaf.rc");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let (mut compiler, resource) = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let rc = sdk_rc(&arch);
        let res = out.join("teleaf.res");
        let mut cmd = Command::new(rc);
        cmd.args(["/nologo", "/fo"])
            .arg(&res)
            .arg("icons/teleaf.rc");
        (cmd, res)
    } else {
        println!("cargo:rerun-if-env-changed=WINDRES");
        let windres = env::var_os("WINDRES").unwrap_or_else(|| {
            if cfg!(windows) {
                "windres".into()
            } else {
                format!("{arch}-w64-mingw32-windres").into()
            }
        });
        let obj = out.join("teleaf-icon.o");
        let mut cmd = Command::new(windres);
        cmd.args(["-i", "icons/teleaf.rc", "-O", "coff", "-o"])
            .arg(&obj);
        (cmd, obj)
    };
    let status = compiler
        .status()
        .expect("Windows resource compiler required for the Teleaf application icon");
    assert!(
        status.success(),
        "Windows icon compilation failed: {status}"
    );
    println!("cargo:rustc-link-arg-bin=teleaf-nsh={}", resource.display());
}

fn sdk_rc(_arch: &str) -> PathBuf {
    #[cfg(windows)]
    if let Some(sdk) = find_msvc_tools::find_windows_sdk(_arch)
        && let Some(path) = sdk
            .path()
            .map(|dir| dir.join("rc.exe"))
            .find(|path| path.is_file())
    {
        return path;
    }
    "rc.exe".into()
}
