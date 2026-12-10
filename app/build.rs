//! Puts the icon and the name into deox.exe, so Explorer, the taskbar and Task Manager show them.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/icon.ico");
    resource.set("ProductName", "Deox");
    resource.set("FileDescription", "Deox");
    resource.compile().expect("the icon could not be put into the program");
}
