fn main() {
    println!("cargo:rerun-if-changed=assets/smash-sync.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/smash-sync.ico")
        .set("FileDescription", "Smash Sync")
        .set("ProductName", "Smash Sync")
        .compile()
        .expect("Windows icon resource");
}
