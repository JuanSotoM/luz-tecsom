//! Persistencia en NVS (espacio de nombres `"luz"`).
//!
//! Claves: `wifi_ssid`, `wifi_pass` y las del servidor central (`n_global`, `n_clave` y una
//! `n_uNN` por usuario). Cada entrada se escribe solo si su contenido cambió. El estado de la
//! luz ya no se guarda: se recalcula conforme los clientes se conectan.
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, Result};
use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
use log::{info, warn};
use luz_nucleo::servidor::{Entrada, Servidor};

const ESPACIO: &str = "luz";
const K_WIFI_SSID: &str = "wifi_ssid";
const K_WIFI_PASS: &str = "wifi_pass";
/// Claves de versiones anteriores: se borran al cargar.
const K_OBSOLETAS: [&str; 4] = ["admin_pass", "admin_clave", "api_keys", "estado"];

/// Configuración persistente. Los campos públicos son una copia en RAM de lo que hay en NVS;
/// para cambiarlos hay que usar los métodos `guardar_*`, que escriben en la flash.
pub struct Config {
    pub wifi_ssid: Option<String>,
    pub wifi_pass: String,
    /// Lo último leído o escrito del servidor central, para escribir solo las diferencias.
    nucleo: Vec<Entrada>,
    nvs: EspNvs<NvsDefault>,
}

pub type ConfigCompartida = Arc<Mutex<Config>>;

/// `lock()` que no entra en pánico si otro hilo dejó el mutex envenenado.
pub fn bloquear<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Config {
    /// Abre el espacio `"luz"` y lee la red guardada.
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
        info!("config: wifi_ssid={:?}", wifi_ssid);

        Ok(Self { wifi_ssid, wifi_pass, nucleo: Vec::new(), nvs })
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

    /// Lee las entradas del servidor central.
    pub fn leer_nucleo(&mut self) -> Result<Vec<Entrada>> {
        self.nucleo.clear();
        for clave in Servidor::claves() {
            if let Some(valor) = leer_str(&self.nvs, &clave)? {
                self.nucleo.push((clave, valor));
            }
        }
        Ok(self.nucleo.clone())
    }

    /// Deja en NVS exactamente `entradas`, tocando solo lo que difiere. Devuelve cuántas
    /// entradas escribió o borró.
    pub fn guardar_nucleo(&mut self, entradas: &[Entrada]) -> Result<usize> {
        let mut tocadas = 0;
        for (clave, valor) in entradas {
            if !self.nucleo.iter().any(|(k, v)| k == clave && v == valor) {
                self.nvs.set_str(clave, valor)?;
                // Entrada por entrada: si una falla, no se reescriben las que ya están.
                self.nucleo.retain(|(k, _)| k != clave);
                self.nucleo.push((clave.clone(), valor.clone()));
                tocadas += 1;
            }
        }
        while let Some(i) = self.nucleo.iter().position(|(c, _)| !entradas.iter().any(|(k, _)| k == c)) {
            self.nvs.remove(&self.nucleo[i].0)?;
            self.nucleo.remove(i);
            tocadas += 1;
        }
        Ok(tocadas)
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
