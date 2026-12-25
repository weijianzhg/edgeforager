use std::env;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(analyst_host)");
    println!("cargo:rerun-if-changed=build.rs");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if os == "linux" {
        println!("cargo:rustc-cfg=analyst_host");
    } else if os == "macos" && env::var_os("CARGO_FEATURE_MACOS_ANALYST").is_some() {
        assert_eq!(
            env::var("CARGO_CFG_TARGET_ARCH").unwrap(),
            "aarch64",
            "OpenShell on macOS requires Apple silicon"
        );
        // Never send a Mach-O desktop build or an x86 worker into an ARM guest.
        use std::io::Read;
        println!("cargo:rerun-if-env-changed=EDGEFORAGER_GUEST_BIN");
        let guest = env::var("EDGEFORAGER_GUEST_BIN").expect("Run ./install.sh --analyst first");
        println!("cargo:rerun-if-changed={guest}");
        let mut header = [0; 20];
        std::fs::File::open(&guest)
            .expect("Missing OpenShell guest")
            .read_exact(&mut header)
            .expect("Truncated OpenShell guest");
        assert!(
            header.starts_with(b"\x7fELF\x02\x01") && header[18..] == [183, 0],
            "Expected an ARM64 Linux ELF guest"
        );
        println!("cargo:rustc-cfg=analyst_host");
    }
}
