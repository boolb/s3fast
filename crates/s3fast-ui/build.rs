fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        println!("cargo:rerun-if-changed=assets/icon_active.ico");
        println!("cargo:rerun-if-changed=assets/icon_paused.ico");
        println!("cargo:rerun-if-changed=assets/s3fast.rc");
        embed_resource::compile("assets/s3fast.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
