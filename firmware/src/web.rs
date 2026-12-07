//! Servidor HTTP: página embebida y API JSON.
//!
//! - Los GET son públicos. Todo POST exige la key fija [`API_KEY`], en `X-API-Key: <key>`
//!   o en `Authorization: Bearer <key>`; si falta o no coincide → 401.
//! - La página (`GET /`) se sirve con el marcador `__API_KEY__` ya reemplazado por la key.
//! - La documentación del API vive en `docs/API.md` (única fuente): se incrusta al compilar y
//!   se sirve en `GET /api` (HTML) y `GET /api.md` (Markdown). Al tocar una ruta, actualízala.
//! - Cuerpos JSON de hasta [`MAX_CUERPO`] bytes (salvo `/api/ota`).
//! - Errores: 400 (JSON o valores inválidos), 401 (sin autenticación), 413 (cuerpo grande),
//!   500, siempre con `{"error": "..."}`.
//! - Las rutas que cambian el estado escriben en `EstadoCompartido` y responden con el
//!   `Estado` completo; el hilo de efectos lo lee y el hilo de `config` lo persiste.
use std::sync::Mutex;

use anyhow::Result;
use esp_idf_svc::http::Method;
use esp_idf_svc::http::server::{Configuration, EspHttpConnection, EspHttpServer, Request};
use esp_idf_svc::io::Write;
use esp_idf_svc::sys;
use log::{info, warn};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::config::{ConfigCompartida, bloquear};
use crate::estado::{Efecto, Estado, EstadoCompartido, NUM_TIRAS, Rgb};
use crate::ota;
use crate::wifi::Wifi;

/// Límite de cuerpo para las rutas JSON.
pub const MAX_CUERPO: usize = 2048;
const INDEX_HTML: &str = include_str!("web/index.html");
/// Documentación del API: el mismo `docs/API.md` del repositorio, incrustado al compilar.
/// Se sirve en `GET /api` (renderizado por `web/api.html`) y en crudo en `GET /api.md`.
const API_MD: &str = include_str!("../docs/API.md");
const API_HTML: &str = include_str!("web/api.html");
/// Marcador de `web/api.html` que se reemplaza por el Markdown (escapado para HTML).
const MARCADOR_API_MD: &str = "__API_MD__";

/// Única API key, fija en el firmware. Para cambiarla: editar esta línea y recompilar (y
/// flashear o subir por OTA). La página la recibe en `GET /` (marcador `__API_KEY__`).
pub const API_KEY: &str = "luz-c7ae22622d55e8a2";
/// Marcador del HTML que se reemplaza por [`API_KEY`] al arrancar.
const MARCADOR_API_KEY: &str = "__API_KEY__";
const ERROR_KEY: &str = "falta o es incorrecta la API key";

/// Lo que necesitan los handlers. Todo es `Clone + Send`.
#[derive(Clone)]
pub struct Contexto {
    pub estado: EstadoCompartido,
    pub config: ConfigCompartida,
    pub wifi: Wifi,
}

type Req<'a, 'b> = Request<&'a mut EspHttpConnection<'b>>;

/// Error de la API: código HTTP + mensaje para `{"error": ...}`.
#[derive(Debug)]
pub struct ErrorApi {
    pub status: u16,
    pub mensaje: String,
}

impl ErrorApi {
    fn new(status: u16, mensaje: impl Into<String>) -> Self {
        Self { status, mensaje: mensaje.into() }
    }
    fn invalido(mensaje: impl Into<String>) -> Self {
        Self::new(400, mensaje)
    }
}

impl From<anyhow::Error> for ErrorApi {
    fn from(e: anyhow::Error) -> Self {
        warn!("web: error interno: {e:?}");
        Self::new(500, format!("{e}"))
    }
}

/// Arranca el servidor en el puerto 80 y registra las rutas. Hay que conservar el valor
/// devuelto (si se suelta, el servidor se detiene).
pub fn iniciar(ctx: Contexto) -> Result<EspHttpServer<'static>> {
    // 16 rutas registradas: margen para crecer sin que `fn_handler` falle al arrancar.
    let conf = Configuration {
        stack_size: 10240,
        max_uri_handlers: 24,
        max_open_sockets: 5,
        lru_purge_enable: true,
        ..Default::default()
    };
    let mut srv = EspHttpServer::new(&conf)?;

    // La página con la key ya puesta: se calcula una sola vez, aquí.
    if !INDEX_HTML.contains(MARCADOR_API_KEY) {
        warn!("web: index.html no contiene {MARCADOR_API_KEY}; la página no podrá hacer POST");
    }
    let pagina = INDEX_HTML.replace(MARCADOR_API_KEY, API_KEY);
    srv.fn_handler("/", Method::Get, move |req| -> Result<()> {
        let mut resp = req.into_response(
            200,
            Some("OK"),
            &[("Content-Type", "text/html; charset=utf-8"), ("Cache-Control", "no-cache")],
        )?;
        resp.write_all(pagina.as_bytes())?;
        Ok(())
    })?;

    // Documentación: docs/API.md con la key real en lugar de `__API_KEY__`.
    let doc_md = API_MD.replace(MARCADOR_API_KEY, API_KEY);
    let doc_html = API_HTML.replace(MARCADOR_API_MD, &escapar_html(&doc_md));
    srv.fn_handler("/api", Method::Get, move |req| -> Result<()> {
        let mut resp = req.into_response(
            200,
            Some("OK"),
            &[("Content-Type", "text/html; charset=utf-8"), ("Cache-Control", "no-cache")],
        )?;
        resp.write_all(doc_html.as_bytes())?;
        Ok(())
    })?;
    srv.fn_handler("/api.md", Method::Get, move |req| -> Result<()> {
        let mut resp = req.into_response(
            200,
            Some("OK"),
            &[("Content-Type", "text/markdown; charset=utf-8"), ("Cache-Control", "no-cache")],
        )?;
        resp.write_all(doc_md.as_bytes())?;
        Ok(())
    })?;

    {
        let ctx = ctx.clone();
        srv.fn_handler("/api/estado", Method::Get, move |req| -> Result<()> {
            let e = bloquear(&ctx.estado).clone();
            responder_json(req, 200, &e)
        })?;
    }

    srv.fn_handler("/api/efectos", Method::Get, |req| -> Result<()> {
        responder_json(req, 200, &lista_efectos())
    })?;

    {
        let ctx = ctx.clone();
        srv.fn_handler("/api/info", Method::Get, move |req| -> Result<()> {
            responder_json(req, 200, &info(&ctx))
        })?;
    }

    {
        let ctx = ctx.clone();
        srv.fn_handler("/api/wifi", Method::Get, move |req| -> Result<()> {
            let w = ctx.wifi.info();
            let ssid = bloquear(&ctx.config).wifi_ssid.clone();
            responder_json(
                req,
                200,
                &json!({ "ssid": ssid, "conectado": w.conectado, "modo": w.modo.como_str() }),
            )
        })?;
    }

    {
        let ctx = ctx.clone();
        srv.fn_handler("/api/wifi/redes", Method::Get, move |req| -> Result<()> {
            match ctx.wifi.escanear() {
                Ok(redes) => responder_json(req, 200, &redes),
                Err(e) => responder_json(req, 500, &json!({ "error": format!("{e}") })),
            }
        })?;
    }

    post_json(&mut srv, "/api/encender", &ctx, |ctx, p: PetEncender| {
        Ok(modificar(&ctx.estado, |e| e.encendido = p.encendido))
    })?;

    post_json(&mut srv, "/api/color", &ctx, |ctx, p: PetColor| {
        let tiras = p.tira.indices()?;
        Ok(modificar(&ctx.estado, |e| {
            for i in tiras.iter().copied() {
                e.tiras[i].efecto = Efecto::Solido;
                e.tiras[i].color = p.rgb;
            }
            if let Some(b) = p.brillo {
                e.brillo = b;
            }
            e.encendido = true; // aplicar un color enciende la luz
        }))
    })?;

    post_json(&mut srv, "/api/efecto", &ctx, |ctx, p: PetEfecto| {
        let tiras = p.tira.indices()?;
        if let Some(v) = p.velocidad {
            if v > 100 {
                return Err(ErrorApi::invalido("velocidad debe estar entre 0 y 100"));
            }
        }
        Ok(modificar(&ctx.estado, |e| {
            for i in tiras.iter().copied() {
                e.tiras[i].efecto = p.nombre;
                if let Some(v) = p.velocidad {
                    e.tiras[i].velocidad = v;
                }
                if let Some(c) = p.color {
                    e.tiras[i].color = c;
                }
            }
            e.encendido = true; // aplicar un efecto enciende la luz
        }))
    })?;

    post_json(&mut srv, "/api/brillo", &ctx, |ctx, p: PetBrillo| {
        Ok(modificar(&ctx.estado, |e| e.brillo = p.brillo))
    })?;

    post_json(&mut srv, "/api/oficina", &ctx, |ctx, p: PetOficina| {
        let color: Rgb = match p.estado.as_str() {
            "libre" => [255, 255, 255], // el motor limita el blanco a 0xA7
            "en_junta" => [255, 0, 0],
            _ => return Err(ErrorApi::invalido("estado debe ser \"libre\" o \"en_junta\"")),
        };
        Ok(modificar(&ctx.estado, |e| {
            for t in e.tiras.iter_mut() {
                t.efecto = Efecto::Solido;
                t.color = color;
            }
            e.brillo = 255;
            e.encendido = true;
        }))
    })?;

    {
        let ctx = ctx.clone();
        srv.fn_handler("/api/wifi", Method::Post, move |mut req| -> Result<()> {
            let p: PetWifi = match autenticar(&req).and_then(|_| leer_json(&mut req)) {
                Ok(p) => p,
                Err(e) => return responder_error(req, e),
            };
            let ssid = p.ssid.trim().to_owned();
            if let Err(e) = validar_wifi(&ssid, &p.clave) {
                return responder_error(req, e);
            }
            if let Err(e) = bloquear(&ctx.config).guardar_wifi(&ssid, &p.clave) {
                return responder_error(req, e.into());
            }
            responder_json(req, 200, &json!({ "ok": true, "mensaje": "reconectando" }))?;
            // Después de responder: el supervisor puede cortar la conexión actual.
            let ssid = (!ssid.is_empty()).then_some(ssid);
            ctx.wifi.cambiar_credenciales(ssid, p.clave)?;
            Ok(())
        })?;
    }

    srv.fn_handler("/api/ota", Method::Post, |req| -> Result<()> {
        if let Err(e) = autenticar(&req) {
            return responder_error(req, e);
        }
        ota::recibir(req)
    })?;

    srv.fn_handler("/api/reiniciar", Method::Post, |req| -> Result<()> {
        if let Err(e) = autenticar(&req) {
            return responder_error(req, e);
        }
        responder_json(
            req,
            200,
            &json!({ "ok": true, "reinicio_ms": ota::RETARDO_REINICIO.as_millis() as u64 }),
        )?;
        ota::reiniciar_en(ota::RETARDO_REINICIO);
        Ok(())
    })?;

    info!("web: servidor HTTP en el puerto {}", conf.http_port);
    Ok(srv)
}

// ---------------------------------------------------------------------------
// Peticiones

/// `"tira"`: 0, 1 o `"todas"`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Tira {
    Indice(usize),
    Nombre(String),
}

impl Tira {
    fn indices(&self) -> Result<Vec<usize>, ErrorApi> {
        match self {
            Tira::Indice(i) if *i < NUM_TIRAS => Ok(vec![*i]),
            Tira::Nombre(s) if s == "todas" => Ok((0..NUM_TIRAS).collect()),
            _ => Err(ErrorApi::invalido(format!(
                "tira debe ser 0..{} o \"todas\"",
                NUM_TIRAS - 1
            ))),
        }
    }
}

#[derive(Deserialize)]
struct PetEncender {
    encendido: bool,
}

#[derive(Deserialize)]
struct PetColor {
    tira: Tira,
    rgb: Rgb,
    brillo: Option<u8>,
}

#[derive(Deserialize)]
struct PetEfecto {
    tira: Tira,
    nombre: Efecto,
    velocidad: Option<u8>,
    color: Option<Rgb>,
}

#[derive(Deserialize)]
struct PetBrillo {
    brillo: u8,
}

#[derive(Deserialize)]
struct PetOficina {
    estado: String,
}

#[derive(Deserialize)]
struct PetWifi {
    ssid: String,
    #[serde(default)]
    clave: String,
}

fn validar_wifi(ssid: &str, clave: &str) -> Result<(), ErrorApi> {
    if ssid.len() > 32 {
        return Err(ErrorApi::invalido("el SSID no puede tener más de 32 bytes"));
    }
    if !clave.is_empty() && !(8..=63).contains(&clave.len()) {
        return Err(ErrorApi::invalido("la clave Wi-Fi debe tener entre 8 y 63 caracteres (o ir vacía si la red es abierta)"));
    }
    Ok(())
}

/// Registra un POST con API key, lectura de cuerpo (≤ 2 KB) y JSON. `f` devuelve el
/// estado que se responde con 200.
fn post_json<T, F>(srv: &mut EspHttpServer<'static>, uri: &str, ctx: &Contexto, f: F) -> Result<()>
where
    T: DeserializeOwned,
    F: Fn(&Contexto, T) -> Result<Estado, ErrorApi> + Send + 'static,
{
    let ctx = ctx.clone();
    srv.fn_handler(uri, Method::Post, move |mut req| -> Result<()> {
        let r = autenticar(&req).and_then(|_| leer_json::<T>(&mut req)).and_then(|p| f(&ctx, p));
        match r {
            Ok(estado) => responder_json(req, 200, &estado),
            Err(e) => responder_error(req, e),
        }
    })?;
    Ok(())
}

/// Aplica `cambio` al estado compartido y devuelve una copia del resultado.
fn modificar(estado: &Mutex<Estado>, cambio: impl FnOnce(&mut Estado)) -> Estado {
    let mut e = bloquear(estado);
    cambio(&mut e);
    e.clone()
}

// ---------------------------------------------------------------------------
// Autenticación: API key fija

/// 401 si la petición no trae [`API_KEY`] en `X-API-Key` o en `Authorization: Bearer`.
fn autenticar(req: &Req<'_, '_>) -> Result<(), ErrorApi> {
    if key_correcta(req.header("X-API-Key"), req.header("Authorization")) {
        Ok(())
    } else {
        Err(ErrorApi::new(401, ERROR_KEY))
    }
}

/// ¿Alguna de las dos cabeceras trae la key? Se revisan ambas siempre (sin salida temprana).
fn key_correcta(x_api_key: Option<&str>, authorization: Option<&str>) -> bool {
    let por_cabecera = x_api_key.is_some_and(|k| iguales(k.trim().as_bytes(), API_KEY.as_bytes()));
    let por_bearer = authorization
        .and_then(|a| a.trim().split_once(' '))
        .filter(|(esquema, _)| esquema.eq_ignore_ascii_case("bearer"))
        .is_some_and(|(_, k)| iguales(k.trim().as_bytes(), API_KEY.as_bytes()));
    por_cabecera | por_bearer
}

/// Comparación sin salida temprana (tiempo independiente del contenido para igual largo).
fn iguales(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---------------------------------------------------------------------------
// Cuerpo y respuestas

fn leer_cuerpo(req: &mut Req<'_, '_>) -> Result<Vec<u8>, ErrorApi> {
    if let Some(largo) = req.header("Content-Length").and_then(|v| v.trim().parse::<usize>().ok()) {
        if largo > MAX_CUERPO {
            return Err(ErrorApi::new(413, format!("el cuerpo supera {MAX_CUERPO} bytes")));
        }
    }
    let mut buf = vec![0u8; MAX_CUERPO + 1];
    let mut n = 0;
    loop {
        if n == buf.len() {
            return Err(ErrorApi::new(413, format!("el cuerpo supera {MAX_CUERPO} bytes")));
        }
        match req.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) => return Err(ErrorApi::invalido(format!("error leyendo el cuerpo: {e}"))),
        }
    }
    buf.truncate(n);
    Ok(buf)
}

fn leer_json<T: DeserializeOwned>(req: &mut Req<'_, '_>) -> Result<T, ErrorApi> {
    let cuerpo = leer_cuerpo(req)?;
    if cuerpo.is_empty() {
        return Err(ErrorApi::invalido("falta el cuerpo JSON"));
    }
    serde_json::from_slice(&cuerpo).map_err(|e| ErrorApi::invalido(format!("JSON inválido: {e}")))
}

/// Escapa `&`, `<` y `>` para meter texto dentro de un elemento HTML.
fn escapar_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 16);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

fn razon(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    }
}

fn responder_json<T: serde::Serialize + ?Sized>(req: Req<'_, '_>, status: u16, valor: &T) -> Result<()> {
    let cuerpo = serde_json::to_vec(valor)?;
    let mut resp = req.into_response(
        status,
        Some(razon(status)),
        &[("Content-Type", "application/json"), ("Cache-Control", "no-store")],
    )?;
    resp.write_all(&cuerpo)?;
    Ok(())
}

fn responder_error(req: Req<'_, '_>, e: ErrorApi) -> Result<()> {
    if e.status >= 500 {
        warn!("web: {} {}: {}", e.status, razon(e.status), e.mensaje);
    }
    responder_json(req, e.status, &json!({ "error": e.mensaje }))
}

// ---------------------------------------------------------------------------
// GET /api/efectos y /api/info

/// Efectos con los parámetros que usan (según efectos.rs: todos menos `solido` usan la
/// velocidad; `solido`, `marquee` y `respirar` usan el color).
fn lista_efectos() -> Value {
    let lista: Vec<Value> = Efecto::TODOS
        .iter()
        .map(|&e| {
            let usa_color = matches!(e, Efecto::Solido | Efecto::Marquee | Efecto::Respirar);
            let usa_velocidad = !matches!(e, Efecto::Solido);
            json!({ "nombre": e, "color": usa_color, "velocidad": usa_velocidad })
        })
        .collect();
    Value::Array(lista)
}

fn info(ctx: &Contexto) -> Value {
    let w = ctx.wifi.info();
    let heap_libre = unsafe { sys::esp_get_free_heap_size() };
    let uptime_s = unsafe { sys::esp_timer_get_time() } / 1_000_000;
    json!({
        "version": ota::VERSION,
        "ip": w.ip().map(|ip| ip.to_string()),
        "rssi": w.rssi,
        "modo": w.modo.como_str(),
        "ssid": w.ssid,
        "ssid_ap": w.ssid_ap,
        "heap_libre": heap_libre,
        "uptime_s": uptime_s,
        "particion": ota::particion_en_ejecucion(),
        "particion_estado": ota::estado_particion(),
    })
}
