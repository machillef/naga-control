fn main() {
    println!("cargo:rerun-if-changed=assets/naga-control.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/naga-control.ico")
            .compile()
            .expect("embed Naga Control icon");
    }
}
