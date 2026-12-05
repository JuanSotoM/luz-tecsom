//! Actualización OTA en streaming hacia `EspOta`. Ver docs/TAREA.md §4.6.
//!
//! - [`recibir`]: cuerpo de `POST /api/ota` (la autenticación la hace `web.rs` antes).
//! - [`marcar_valida`]: `main` la llama cuando el Wi-Fi y el HTTP están arriba; si no se
//!   llama, con `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y` el bootloader vuelve a la
//!   imagen anterior en el siguiente reinicio.
use std::ffi::CStr;
use std::time::Duration;

use anyhow::Result;
use esp_idf_svc::http::server::{EspHttpConnection, Request};
use esp_idf_svc::io::Write;
use esp_idf_svc::ota::{EspOta, EspOtaUpdate};
use esp_idf_svc::sys;
use log::{error, info, warn};

/// Versión del firmware (Cargo.toml), expuesta en `/api/info`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Tamaño de cada bloque leído de la petición y escrito en la flash.
const BLOQUE: usize = 4096;
/// Tamaño de los slots `ota_0`/`ota_1` en partitions.csv (0x1E0000).
const TAMANO_SLOT: u64 = 0x1E_0000;
/// Timeouts de socket consecutivos tolerados al leer el cuerpo (5 s cada uno en ESP-IDF).
const MAX_TIMEOUTS: u32 = 3;
/// Retardo entre la respuesta 200 y el reinicio.
pub const RETARDO_REINICIO: Duration = Duration::from_millis(500);

/// Marca la partición en ejecución como válida (cancela el rollback pendiente).
pub fn marcar_valida() -> Result<()> {
    let mut ota = EspOta::new()?;
    ota.mark_running_slot_valid()?;
    info!("ota: partición {} marcada como válida", particion_en_ejecucion());
    Ok(())
}

/// Etiqueta de la partición en ejecución (`"ota_0"`, `"ota_1"`…). No usa `EspOta`, así que
/// funciona aunque haya una actualización en curso.
pub fn particion_en_ejecucion() -> String {
    let p = unsafe { sys::esp_ota_get_running_partition() };
    if p.is_null() {
        return "?".into();
    }
    unsafe { CStr::from_ptr((*p).label.as_ptr()) }.to_string_lossy().into_owned()
}

/// Estado OTA de la partición en ejecución: `"valida"`, `"pendiente"` (aún no marcada como
/// válida), `"invalida"`, `"fabrica"` o `"desconocido"`.
#[allow(non_upper_case_globals)]
pub fn estado_particion() -> &'static str {
    let p = unsafe { sys::esp_ota_get_running_partition() };
    if p.is_null() {
        return "desconocido";
    }
    let mut estado: sys::esp_ota_img_states_t = Default::default();
    let err = unsafe { sys::esp_ota_get_state_partition(p, &mut estado) };
    if err == sys::ESP_ERR_NOT_SUPPORTED {
        return "fabrica";
    }
    if err != sys::ESP_OK {
        return "desconocido";
    }
    match estado {
        sys::esp_ota_img_states_t_ESP_OTA_IMG_VALID => "valida",
        sys::esp_ota_img_states_t_ESP_OTA_IMG_NEW
        | sys::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY => "pendiente",
        sys::esp_ota_img_states_t_ESP_OTA_IMG_INVALID
        | sys::esp_ota_img_states_t_ESP_OTA_IMG_ABORTED => "invalida",
        _ => "desconocido",
    }
}

/// Reinicia el chip tras `retardo`, desde un hilo aparte (para que la respuesta HTTP salga).
pub fn reiniciar_en(retardo: Duration) {
    let r = std::thread::Builder::new()
        .name("reinicio".into())
        .stack_size(3072)
        .spawn(move || {
            std::thread::sleep(retardo);
            info!("reiniciando…");
            esp_idf_svc::hal::reset::restart();
        });
    if let Err(e) = r {
        warn!("ota: no se pudo crear el hilo de reinicio ({e}); reinicio inmediato");
        esp_idf_svc::hal::reset::restart();
    }
}

/// Atiende `POST /api/ota`: cuerpo binario (la imagen `.bin` de la app, no la de flash
/// completa) con `Content-Length`. Responde 200 y reinicia a los 500 ms, o
/// 400/413/500 con `{"error": "..."}`.
pub fn recibir(mut req: Request<&mut EspHttpConnection<'_>>) -> Result<()> {
    let total = req
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if total == 0 {
        return responder(req, 400, "falta Content-Length o el cuerpo está vacío");
    }
    if total > TAMANO_SLOT {
        return responder(req, 413, "la imagen no cabe en la partición OTA");
    }

    let mut ota = match EspOta::new() {
        Ok(o) => o,
        Err(_) => return responder(req, 500, "ya hay una actualización en curso"),
    };
    info!("ota: recibiendo {total} bytes");
    let mut update = match ota.initiate_update_with_known_size(total as usize) {
        Ok(u) => u,
        Err(e) => {
            error!("ota: initiate_update: {e}");
            return responder(req, 500, &format!("no se pudo iniciar la OTA: {e}"));
        }
    };

    match copiar(&mut req, &mut update, total) {
        Ok(()) => {}
        Err(msg) => {
            error!("ota: {msg}; abortando");
            let _ = update.abort();
            return responder(req, 500, &msg);
        }
    }

    if let Err(e) = update.complete() {
        error!("ota: complete: {e}");
        return responder(req, 500, &format!("imagen inválida: {e}"));
    }
    info!("ota: imagen escrita y activada; reinicio en {RETARDO_REINICIO:?}");

    let cuerpo = format!(
        "{{\"ok\":true,\"bytes\":{total},\"reinicio_ms\":{}}}",
        RETARDO_REINICIO.as_millis()
    );
    let mut resp = req.into_response(200, Some("OK"), &[("Content-Type", "application/json")])?;
    resp.write_all(cuerpo.as_bytes())?;
    drop(resp);
    reiniciar_en(RETARDO_REINICIO);
    Ok(())
}

fn copiar(
    req: &mut Request<&mut EspHttpConnection<'_>>,
    update: &mut EspOtaUpdate<'_>,
    total: u64,
) -> Result<(), String> {
    let mut buf = vec![0u8; BLOQUE];
    let mut recibidos: u64 = 0;
    let mut timeouts = 0;
    let mut ultimo_log: u64 = 0;
    while recibidos < total {
        match req.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                timeouts = 0;
                update.write(&buf[..n]).map_err(|e| format!("error escribiendo en flash: {e}"))?;
                recibidos += n as u64;
                if recibidos - ultimo_log >= 128 * 1024 {
                    ultimo_log = recibidos;
                    info!("ota: {recibidos}/{total} bytes");
                }
            }
            Err(e) if e.0.code() == sys::HTTPD_SOCK_ERR_TIMEOUT as sys::esp_err_t
                && timeouts < MAX_TIMEOUTS =>
            {
                timeouts += 1;
                warn!("ota: timeout leyendo ({timeouts}/{MAX_TIMEOUTS})");
            }
            Err(e) => return Err(format!("error leyendo la petición: {e}")),
        }
    }
    if recibidos != total {
        return Err(format!("cuerpo incompleto: {recibidos} de {total} bytes"));
    }
    Ok(())
}

fn responder(req: Request<&mut EspHttpConnection<'_>>, status: u16, mensaje: &str) -> Result<()> {
    let razon = match status {
        400 => "Bad Request",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let cuerpo = serde_json::json!({ "error": mensaje }).to_string();
    let mut resp = req.into_response(status, Some(razon), &[("Content-Type", "application/json")])?;
    resp.write_all(cuerpo.as_bytes())?;
    Ok(())
}
