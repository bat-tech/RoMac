fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "RoMac");
        res.set("FileDescription", "RoMac — Roblox Account Manager");
        res.compile().expect("Failed to compile Windows icon resource");
    }
}
