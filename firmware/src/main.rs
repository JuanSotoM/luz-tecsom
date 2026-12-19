mod centro;
mod codificacion;
mod config;
mod efectos;
mod estado;
mod leds;
mod luz;
mod ota;
mod web;
mod wifi;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::nvs::EspDefaultNvsPartition;

use estado::{EstadoCompartido, NUM_TIRAS};
use leds::{SalidaLed, SalidaSpi};

/// Periodo del motor de efectos (50 cuadros por segundo).
const PERIODO_CUADRO: Duration = Duration::from_millis(20);

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();
    log::info!("luz-esp32 v{} arrancando", env!("CARGO_PKG_VERSION"));

    let p = Peripherals::take()?;
    let sysloop = EspSystemEventLoop::take()?;
    let nvs = EspDefaultNvsPartition::take()?;

    // 1. Configuración persistida
    let cfg = config::Config::cargar(nvs.clone())?;
    // Apagada hasta que alguien reporte su estado: un reinicio no restaura el color anterior.
    let estado: EstadoCompartido =
        Arc::new(Mutex::new(estado::Estado { encendido: false, ..Default::default() }));
    let (ssid, pass) = (cfg.wifi_ssid.clone(), cfg.wifi_pass.clone());
    let cfg = cfg.compartida();

    // 2. LEDs + motor de efectos en el núcleo 1 (arranca antes que la red: la luz responde enseguida)
    let salida = SalidaSpi::new(p.spi2, p.spi3, p.pins.gpio32, p.pins.gpio33)?;
    lanzar_efectos(estado.clone(), salida)?;

    // 3. Servidor central: usuarios, sesiones y color de la luz
    let centro = centro::Centro::iniciar(cfg.clone(), estado.clone())?;

    // 4. Wi-Fi (STA o AP de respaldo) en el núcleo 0
    let wifi = wifi::iniciar(p.modem, sysloop.clone(), Some(nvs), ssid, pass)?;

    // 5. Servidor HTTP + API (mantener `_http` vivo)
    let _http = web::iniciar(web::Contexto { estado, config: cfg, wifi: wifi.clone(), centro: centro.clone() })?;

    // 6. Red y servidor arriba: la versión actual es buena (si no, el bootloader hace rollback)
    if let Err(e) = ota::marcar_valida() {
        log::warn!("ota: no se pudo marcar la partición como válida: {e:?}");
    }
    log::info!("listo; partición {}", ota::particion_en_ejecucion());

    lanzar_consola_serial(wifi.clone(), centro)?;

    // Informe de red por serial: al cambiar y cada 60 s. Buscar la línea "RED:".
    // (el RSSI no cuenta como cambio: varía todo el tiempo)
    let mut ultima_clave = String::new();
    let mut ultimo_informe = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let w = wifi.info();
        let clave = format!("{}|{:?}|{}|{:?}|{:?}", w.modo.como_str(), w.ssid, w.conectado, w.ip(), w.ip_ap);
        if clave != ultima_clave || ultimo_informe.elapsed() >= Duration::from_secs(60) {
            println!("{}", linea_red(&w));
            ultima_clave = clave;
            ultimo_informe = Instant::now();
        }
    }
}

/// Una línea fija y fácil de buscar con el estado de red, p. ej.
/// `RED: modo=sta ssid=MiCasa conectado=si ip=192.168.1.15 rssi=-60 url=http://luz.local`
fn linea_red(w: &wifi::InfoWifi) -> String {
    let ip = w.ip().map(|i| i.to_string()).unwrap_or_else(|| "-".into());
    format!(
        "RED: modo={} ssid={} conectado={} ip={} rssi={} ap={} url=http://{}",
        w.modo.como_str(),
        w.ssid.as_deref().unwrap_or("-"),
        if w.conectado { "si" } else { "no" },
        ip,
        w.rssi.map(|r| r.to_string()).unwrap_or_else(|| "-".into()),
        w.ip_ap.map(|_| w.ssid_ap.as_str()).unwrap_or("apagado"),
        if w.conectado { "luz.local".to_string() } else { ip.clone() },
    )
}

/// Consola por serial: `ip` (o `info`) responde con la línea `RED:`; `borrar-clave` olvida la
/// clave del dispositivo, para quien la perdió y tiene acceso físico.
fn lanzar_consola_serial(wifi: wifi::Wifi, centro: centro::CentroCompartido) -> anyhow::Result<()> {
    std::thread::Builder::new().stack_size(4096).spawn(move || {
        use std::io::BufRead;
        let stdin = std::io::stdin();
        let mut linea = String::new();
        loop {
            linea.clear();
            match stdin.lock().read_line(&mut linea) {
                Ok(0) | Err(_) => std::thread::sleep(Duration::from_millis(200)),
                Ok(_) => match linea.trim() {
                    "ip" | "info" | "red" => println!("{}", linea_red(&wifi.info())),
                    "borrar-clave" => {
                        centro.olvidar_clave();
                        println!("clave borrada: la define quien se registre primero");
                    }
                    "" => {}
                    otro => println!("comando desconocido: {otro:?} (usa: ip, borrar-clave)"),
                },
            }
        }
    })?;
    Ok(())
}

/// Hilo del motor de efectos fijado al núcleo 1 (la red queda en el núcleo 0).
fn lanzar_efectos(estado: EstadoCompartido, mut salida: SalidaSpi) -> anyhow::Result<()> {
    ThreadSpawnConfiguration {
        name: Some(c"efectos"),
        stack_size: 8192,
        priority: 10,
        pin_to_core: Some(Core::Core1),
        ..Default::default()
    }
    .set()?;

    std::thread::Builder::new().stack_size(8192).spawn(move || {
        let mut motor = efectos::Motor::new();
        let inicio = Instant::now();
        let mut siguiente = Instant::now();
        loop {
            let copia = estado.lock().map(|e| e.clone()).unwrap_or_default();
            let t_ms = inicio.elapsed().as_millis() as u32;
            let cuadro = motor.cuadro(&copia, t_ms);
            for tira in 0..NUM_TIRAS {
                if let Err(e) = salida.enviar(tira, &cuadro[tira]) {
                    log::error!("leds: error enviando tira {tira}: {e:?}");
                }
            }
            siguiente += PERIODO_CUADRO;
            let ahora = Instant::now();
            if siguiente > ahora {
                std::thread::sleep(siguiente - ahora);
            } else {
                siguiente = ahora; // nos atrasamos: no acumular
            }
        }
    })?;

    // Los hilos siguientes vuelven a la configuración por defecto.
    ThreadSpawnConfiguration::default().set()?;
    log::info!("efectos: hilo en núcleo 1 a {} fps", 1000 / PERIODO_CUADRO.as_millis());
    Ok(())
}
