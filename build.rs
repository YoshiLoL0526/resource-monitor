//! Incrusta el icono y los datos de versión en el ejecutable.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/icon.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "Resource Monitor")
        .set("FileDescription", "Resource Monitor")
        .set_language(0x0C0A) // Español
        .compile()
        .expect("no se pudieron compilar los recursos de Windows");
}
