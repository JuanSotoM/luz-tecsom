//! Persistencia en NVS (espacio de nombres `"luz"`). Ver docs/TAREA.md §4.3.
//!
//! Claves: `wifi_ssid`, `wifi_pass` y `estado` (JSON de [`Estado`]). Las claves de versiones
//! anteriores (`admin_pass`, `admin_clave`, `api_keys`) se borran al cargar: la API ahora usa
//! una key fija en el código (`web::API_KEY`). El estado se guarda con un debounce de 2 s para no desgastar
//! la flash: ver [`Debounce`] e [`iniciar_guardado_estado`].
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
use log::{info, warn};

use crate::estado::{Estado, EstadoCompartido};

const ESPACIO: &str = "luz";
const K_WIFI_SSID: &str = "wifi_ssid";
const K_WIFI_PASS: &str = "wifi_pass";
/// Claves de versiones anteriores (administrador y API keys en NVS): se borran al cargar.
const K_OBSOLETAS: [&str; 3] = ["admin_pass", "admin_clave", "api_keys"];
const K_ESTADO: &str = "estado";

/// Tiempo sin cambios antes de escribir el estado en la flash.
pub const DEBOUNCE_ESTADO: Duration = Duration::from_secs(2);
/// Periodo con el que el hilo de guardado revisa el estado.
const PERIODO_GUARDADO: Duration = Duration::from_millis(250);

/// Configuración persistente. Los campos públicos son una copia en RAM de lo que hay en NVS;
/// para cambiarlos hay que usar los métodos `guardar_*`, que escriben en la flash.
pub struct Config {
    pub wifi_ssid: Option<String>,
    pub wifi_pass: String,
    /// Último estado escrito en NVS (no el estado en vivo, que está en `EstadoCompartido`).
    pub estado: Estado,
    nvs: EspNvs<NvsDefault>,
}

pub type ConfigCompartida = Arc<Mutex<Config>>;

/// `lock()` que no entra en pánico si otro hilo dejó el mutex envenenado.
pub fn bloquear<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Config {
    /// Abre el espacio `"luz"` y lee todas las claves. Un JSON de estado corrupto se
    /// reemplaza por `Estado::default()` (con un aviso en el log).
    pub fn cargar(particion: EspDefaultNvsPartition) -> Result<Self> {
        let nvs = EspNvs::new(particion, ESPACIO, true).context("abriendo NVS \"luz\"")?;

        let wifi_ssid = leer_str(&nvs, K_WIFI_SSID)?.filter(|s| !s.is_empty());
        let wifi_pass = leer_str(&nvs, K_WIFI_PASS)?.unwrap_or_default();
        for clave in K_OBSOLETAS {
            match nvs.remove(clave) {
                Ok(true) => info!("config: borrada la clave obsoleta \"{clave}\""),
                Ok(false) => {}
                Err(e) => warn!("config: no se pudo borrar \"{clave}\": {e:?}"),
            }
        }
        let estado = match leer_str(&nvs, K_ESTADO)? {
            Some(json) => serde_json::from_str(&json).unwrap_or_else(|e| {
                warn!("config: estado guardado inválido ({e}); se usa el de fábrica");
                Estado::default()
            }),
            None => Estado::default(),
        };

        info!("config: wifi_ssid={:?}", wifi_ssid);

        Ok(Self { wifi_ssid, wifi_pass, estado, nvs })
    }

    /// Envuelve la configuración en `Arc<Mutex<…>>`.
    pub fn compartida(self) -> ConfigCompartida {
        Arc::new(Mutex::new(self))
    }

    /// Guarda las credenciales Wi-Fi. Un `ssid` vacío borra la red guardada (el equipo
    /// quedará en modo AP).
    pub fn guardar_wifi(&mut self, ssid: &str, pass: &str) -> Result<()> {
        if ssid.is_empty() {
            self.nvs.remove(K_WIFI_SSID)?;
            self.nvs.remove(K_WIFI_PASS)?;
            self.wifi_ssid = None;
            self.wifi_pass.clear();
        } else {
            self.nvs.set_str(K_WIFI_SSID, ssid)?;
            self.nvs.set_str(K_WIFI_PASS, pass)?;
            self.wifi_ssid = Some(ssid.to_owned());
            self.wifi_pass = pass.to_owned();
        }
        info!("config: credenciales Wi-Fi guardadas (ssid={:?})", self.wifi_ssid);
        Ok(())
    }

    /// Escribe el estado en NVS de inmediato, solo si difiere del último guardado.
    /// Para el debounce usar [`iniciar_guardado_estado`] o [`Debounce`].
    pub fn guardar_estado(&mut self, estado: &Estado) -> Result<()> {
        if *estado == self.estado {
            return Ok(());
        }
        let json = serde_json::to_string(estado)?;
        self.nvs.set_str(K_ESTADO, &json)?;
        self.estado = estado.clone();
        info!("config: estado guardado ({} bytes)", json.len());
        Ok(())
    }
}

fn leer_str(nvs: &EspNvs<NvsDefault>, clave: &str) -> Result<Option<String>> {
    // `str_len` incluye el NUL final.
    let Some(largo) = nvs.str_len(clave)? else {
        return Ok(None);
    };
    let mut buf = vec![0u8; largo.max(1)];
    Ok(nvs.get_str(clave, &mut buf)?.map(str::to_owned))
}

/// Lógica pura del debounce: guardar solo cuando el estado lleva `DEBOUNCE_ESTADO` sin
/// cambiar y es distinto del último guardado.
pub struct Debounce {
    ultimo_visto: Option<Estado>,
    desde: Instant,
}

impl Default for Debounce {
    fn default() -> Self {
        Self::new()
    }
}

impl Debounce {
    pub fn new() -> Self {
        Self { ultimo_visto: None, desde: Instant::now() }
    }

    /// Devuelve `Some(estado)` cuando hay que escribirlo ahora.
    pub fn tick(&mut self, actual: &Estado, guardado: &Estado, ahora: Instant) -> Option<Estado> {
        if self.ultimo_visto.as_ref() != Some(actual) {
            self.ultimo_visto = Some(actual.clone());
            self.desde = ahora;
            return None;
        }
        if actual != guardado && ahora.duration_since(self.desde) >= DEBOUNCE_ESTADO {
            return Some(actual.clone());
        }
        None
    }
}

/// Lanza un hilo que guarda `estado` en NVS ~2 s después del último cambio.
pub fn iniciar_guardado_estado(
    config: ConfigCompartida,
    estado: EstadoCompartido,
) -> Result<JoinHandle<()>> {
    let hilo = std::thread::Builder::new()
        .name("guardar_estado".into())
        .stack_size(6144)
        .spawn(move || {
            let mut debounce = Debounce::new();
            loop {
                std::thread::sleep(PERIODO_GUARDADO);
                let actual = bloquear(&estado).clone();
                let mut cfg = bloquear(&config);
                if let Some(e) = debounce.tick(&actual, &cfg.estado, Instant::now()) {
                    if let Err(err) = cfg.guardar_estado(&e) {
                        warn!("config: no se pudo guardar el estado: {err:?}");
                        // Reintentar dentro de otros DEBOUNCE_ESTADO, no en cada tick.
                        debounce.desde = Instant::now();
                    }
                }
            }
        })?;
    Ok(hilo)
}
