fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=resources.rc");
        println!("cargo:rerun-if-changed=capslock-alt.manifest");
        println!("cargo:rerun-if-changed=capslock.ico");
        embed_resource::compile("resources.rc", embed_resource::NONE)
            .manifest_required()
            .expect("could not compile the Windows resources");
    }
}
