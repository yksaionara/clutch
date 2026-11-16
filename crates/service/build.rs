fn main() {
    println!("cargo:rerun-if-changed=assets/clutch.rc");
    println!("cargo:rerun-if-changed=assets/clutch.manifest");
    embed_resource::compile("assets/clutch.rc", embed_resource::NONE).manifest_required().unwrap();
}
