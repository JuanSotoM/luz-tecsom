//! Lista los dispositivos Luzly de la red: `cargo run --example buscar`.
fn main() -> std::io::Result<()> {
    for d in luzly::descubrimiento::buscar(std::time::Duration::from_secs(2))? {
        println!("{} en {}", d.id, d.direccion);
    }
    Ok(())
}
