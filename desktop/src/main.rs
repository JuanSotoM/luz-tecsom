// Sin consola en Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::fs::{self, File};
use std::path::Path;
use std::sync::Mutex;

use luzly::{ajustes, app, plataforma};

/// Tamaño a partir del cual el registro anterior se aparta al arrancar.
const MAX_REGISTRO: u64 = 1024 * 1024;

fn registro(carpeta: &Path) -> std::io::Result<File> {
    let ruta = carpeta.join("registro.log");
    if fs::metadata(&ruta).is_ok_and(|m| m.len() > MAX_REGISTRO) {
        fs::rename(&ruta, carpeta.join("registro.anterior.log"))?;
    }
    File::options().create(true).append(true).open(ruta)
}

/// `--detectar`: imprime las lecturas crudas de cámara y micrófono. Para comprobar la
/// detección en cada equipo sin necesitar el dispositivo.
fn detectar() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || plataforma::vigilar(tx));
    let inicio = std::time::Instant::now();
    let mut anterior = None;
    println!("Abre y cierra la cámara o el micrófono. Ctrl+C para terminar.");
    for l in rx {
        if anterior != Some(l) {
            let texto = |v| match v {
                Some(true) => "EN USO",
                Some(false) => "en reposo",
                None => "no se puede saber",
            };
            println!(
                "{:7.2} s  cámara: {:<18} micrófono: {:<18} → {:?}",
                inicio.elapsed().as_secs_f32(),
                texto(l.camara),
                texto(l.microfono),
                l.disponibilidad()
            );
            anterior = Some(l);
        }
    }
}

/// En Windows el programa no tiene consola propia: se une a la de quien lo lanzó.
fn usar_consola() {
    #[cfg(windows)]
    // SAFETY: no recibe punteros; si no hay consola a la que unirse, no hace nada.
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("--detectar") => {
            usar_consola();
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::WARN)
                .init();
            detectar();
            return Ok(());
        }
        Some("--version") => {
            usar_consola();
            println!("luzly {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }
    let carpeta = ajustes::carpeta()?;
    let Some(_candado) = ajustes::instancia_unica(&carpeta)? else {
        return Ok(()); // ya está en marcha
    };
    let nivel = if std::env::var_os("LUZLY_DEPURAR").is_some() {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    };
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(nivel)
        .with_writer(Mutex::new(registro(&carpeta)?))
        .init();
    std::panic::set_hook(Box::new(|p| tracing::error!("pánico: {p}")));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "inicio");
    let ajustes = ajustes::Ajustes::cargar(&carpeta)?;
    app::ejecutar(carpeta, ajustes)
        .inspect_err(|e| tracing::error!(error = %e, "fin con error"))?;
    tracing::info!("fin");
    Ok(())
}
