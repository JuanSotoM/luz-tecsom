//! Simulador del ESP32 para probar la aplicación sin el dispositivo.
//!
//!     cargo run --example simulador [-- 127.0.0.1:8080]
//!
//! Escribe `a` + Enter para apagar y encender (reinicio), `q` para terminar.
#[path = "../tests/soporte/mod.rs"]
mod soporte;

use std::time::Duration;

#[tokio::main(flavor = "multi_thread", worker_threads = 1)]
async fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:8080".into());
    let mut s = soporte::Simulador::nuevo("Luz-SIM", &dir, &[]).await;
    println!("simulador en http://{}", s.dir);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    let mut anterior = String::new();
    loop {
        tokio::select! {
            Some(l) = rx.recv() => match l.trim() {
                "a" => {
                    let guardado = s.apagar().await;
                    println!("reiniciando…");
                    s = soporte::Simulador::nuevo("Luz-SIM", &dir, &guardado).await;
                }
                "q" => return,
                _ => {}
            },
            () = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
        let i = s.estado();
        let usuarios: Vec<_> = i
            .usuarios
            .iter()
            .map(|u| format!("{}={:?}", u.nombre, u.estado))
            .collect();
        let color = i.general.color.map_or("-".into(), |c| c.to_string());
        let linea = format!(
            "luz={:?} color={color} rev={} [{}]",
            i.general.estado,
            i.rev,
            usuarios.join(", ")
        );
        if linea != anterior {
            println!("{linea}");
            anterior = linea;
        }
    }
}
