fn main() {
    println!("cargo:rerun-if-changed=empaquetado/iconos/luzly.ico");
    #[cfg(windows)]
    if let Err(e) = winresource::WindowsResource::new()
        .set_icon("empaquetado/iconos/luzly.ico")
        .compile()
    {
        // Sin el compilador de recursos la aplicación funciona igual, con el icono genérico.
        println!("cargo:warning=no se pudo incrustar el icono: {e}");
    }
}
