fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    #[cfg(windows)]
    {
        let mut resource = winres::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource
            .compile()
            .expect("compile Grok GUI Windows icon resource");

        // GNU's linker does not extract an archive member containing only resources.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
            let out_dir = std::env::var_os("OUT_DIR").expect("Cargo build output directory");
            let resource_object = std::path::Path::new(&out_dir).join("resource.o");
            println!(
                "cargo:rustc-link-arg-bin=GrokDesktop={}",
                resource_object.display()
            );
        }
    }
}
