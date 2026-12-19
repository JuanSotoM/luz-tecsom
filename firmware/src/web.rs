//! Servidor HTTP: página embebida, API JSON y WebSocket de los clientes de escritorio.
//!
//! - `/api/v1/…` es el API del servidor central (`docs/protocolo.md`); la lógica vive en
//!   `centro.rs` y `luz_nucleo`.
//! - El resto de `/api/…` es la administración del equipo (Wi-Fi, OTA) y el control manual
//!   de la luz, que solo funciona con el modo manual activado.
//! - Todo POST y DELETE exige la clave del dispositivo, en `X-API-Key: <clave>` o en
//!   `Authorization: Bearer <clave>`.
//! - La documentación del API vive en `docs/API.md` (única fuente): se incrusta al compilar y
//!   se sirve en `GET /api` (HTML) y `GET /api.md` (Markdown). Al tocar una ruta, actualízala.
//! - Cuerpos JSON de hasta [`MAX_CUERPO`] bytes (salvo `/api/ota`).
//! - Errores: siempre `{"codigo": "...", "error": "..."}`.
use anyhow::Result;
use esp_idf_svc::http::Method;
use esp_idf_svc::http::server::{Configuration, EspHttpConnection, EspHttpServer, Request};
use esp_idf_svc::io::Write;
use esp_idf_svc::sys;
use log::{info, warn};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use luz_nucleo::protocolo::{self, Codigo, ErrorApi, Info, MAX_CONEXIONES, MAX_USUARIOS, Registro};

use crate::centro::CentroCompartido;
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

/// Lo que necesitan los handlers. Todo es `Clone + Send`.
#[derive(Clone)]
pub struct Contexto {
    pub estado: EstadoCompartido,
    pub config: ConfigCompartida,
    pub wifi: Wifi,
    pub centro: CentroCompartido,
}

type Req<'a, 'b> = Request<&'a mut EspHttpConnection<'b>>;

fn invalido(mensaje: impl Into<String>) -> ErrorApi {
    ErrorApi::new(Codigo::Invalido, mensaje)
}

fn interno(e: impl std::fmt::Debug + std::fmt::Display) -> ErrorApi {
    warn!("web: error interno: {e:?}");
    ErrorApi::new(Codigo::Interno, e.to_string())
}

/// Cabecera común: los sockets HTTP se sueltan enseguida, para no quitarle el sitio a los
/// WebSocket cuando hay muchos clientes.
const CERRAR: (&str, &str) = ("Connection", "close");
const HTML: [(&str, &str); 3] =
    [("Content-Type", "text/html; charset=utf-8"), ("Cache-Control", "no-cache"), CERRAR];

/// Arranca el servidor en el puerto 80 y registra las rutas. Hay que conservar el valor
/// devuelto (si se suelta, el servidor se detiene).
pub fn iniciar(ctx: Contexto) -> Result<EspHttpServer<'static>> {
    // 23 rutas registradas: margen para crecer sin que `fn_handler` falle al arrancar.
    let conf = Configuration {
        stack_size: 10240,
        max_uri_handlers: 28,
        // Los WebSocket más tres para HTTP (página, registro, OTA). Con todo ocupado se
        // cierra el socket más inactivo.
        max_open_sockets: MAX_CONEXIONES + 3,
        lru_purge_enable: true,
        uri_match_wildcard: true,
        ..Default::default()
    };
    let mut srv = EspHttpServer::new(&conf)?;

    srv.fn_handler("/", Method::Get, |req| -> Result<()> {
        req.into_response(200, Some("OK"), &HTML)?.write_all(INDEX_HTML.as_bytes())?;
        Ok(())
    })?;

    // Todo sale directo de la flash: no se guardan copias en RAM.
    srv.fn_handler("/api", Method::Get, |req| -> Result<()> {
        let (antes, despues) = API_HTML.split_once(MARCADOR_API_MD).unwrap_or((API_HTML, ""));
        let mut resp = req.into_response(200, Some("OK"), &HTML)?;
        resp.write_all(antes.as_bytes())?;
        for linea in API_MD.split_inclusive('\n') {
            resp.write_all(escapar_html(linea).as_bytes())?;
        }
        resp.write_all(despues.as_bytes())?;
        Ok(())
    })?;
    srv.fn_handler("/api.md", Method::Get, |req| -> Result<()> {
        let tipo = [("Content-Type", "text/markdown; charset=utf-8"), ("Cache-Control", "no-cache"), CERRAR];
        req.into_response(200, Some("OK"), &tipo)?.write_all(API_MD.as_bytes())?;
        Ok(())
    })?;

    registrar_v1(&mut srv, &ctx)?;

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
            // Con clave: escanear ocupa el servidor varios segundos.
            match autenticar(&ctx, &req).and_then(|_| ctx.wifi.escanear().map_err(interno)) {
                Ok(redes) => responder_json(req, 200, &redes),
                Err(e) => responder_error(req, e),
            }
        })?;
    }

    post_manual(&mut srv, "/api/encender", &ctx, |ctx, p: PetEncender| {
        ctx.centro.modificar_manual(|e| e.encendido = p.encendido)
    })?;

    post_manual(&mut srv, "/api/color", &ctx, |ctx, p: PetColor| {
        let tiras = p.tira.indices()?;
        ctx.centro.modificar_manual(|e| {
            for i in tiras.iter().copied() {
                e.tiras[i].efecto = Efecto::Solido;
                e.tiras[i].color = p.rgb;
            }
            if let Some(b) = p.brillo {
                e.brillo = b;
            }
            e.encendido = true; // aplicar un color enciende la luz
        })
    })?;

    post_manual(&mut srv, "/api/efecto", &ctx, |ctx, p: PetEfecto| {
        let tiras = p.tira.indices()?;
        if let Some(v) = p.velocidad {
            if v > 100 {
                return Err(invalido("velocidad debe estar entre 0 y 100"));
            }
        }
        ctx.centro.modificar_manual(|e| {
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
        })
    })?;

    post_json(&mut srv, "/api/brillo", &ctx, |ctx, p: PetBrillo| {
        Ok(ctx.centro.fijar_brillo(p.brillo))
    })?;

    post_manual(&mut srv, "/api/oficina", &ctx, |ctx, p: PetOficina| {
        let color: Rgb = match p.estado.as_str() {
            "libre" => [255, 255, 255], // el motor limita el blanco a 0xA7
            "en_junta" => [255, 0, 0],
            _ => return Err(invalido("estado debe ser \"libre\" o \"en_junta\"")),
        };
        ctx.centro.modificar_manual(|e| {
            for t in e.tiras.iter_mut() {
                t.efecto = Efecto::Solido;
                t.color = color;
            }
            e.brillo = 255;
            e.encendido = true;
        })
    })?;

    {
        let ctx = ctx.clone();
        srv.fn_handler("/api/wifi", Method::Post, move |mut req| -> Result<()> {
            let p: PetWifi = match autenticar(&ctx, &req).and_then(|_| leer_json(&mut req)) {
                Ok(p) => p,
                Err(e) => return responder_error(req, e),
            };
            let ssid = p.ssid.trim().to_owned();
            if let Err(e) = validar_wifi(&ssid, &p.clave) {
                return responder_error(req, e);
            }
            if let Err(e) = bloquear(&ctx.config).guardar_wifi(&ssid, &p.clave) {
                return responder_error(req, interno(e));
            }
            responder_json(req, 200, &json!({ "ok": true, "mensaje": "reconectando" }))?;
            // Después de responder: el supervisor puede cortar la conexión actual.
            let ssid = (!ssid.is_empty()).then_some(ssid);
            ctx.wifi.cambiar_credenciales(ssid, p.clave)?;
            Ok(())
        })?;
    }

    let c = ctx.clone();
    srv.fn_handler("/api/ota", Method::Post, move |req| -> Result<()> {
        if let Err(e) = autenticar(&c, &req) {
            return responder_error(req, e);
        }
        // Si sale bien, el equipo se reinicia: que no se pierda nada ya confirmado.
        c.centro.guardar();
        c.centro.pausar_vencimiento(true);
        let r = ota::recibir(req);
        c.centro.pausar_vencimiento(false);
        r
    })?;

    let c = ctx.clone();
    srv.fn_handler("/api/reiniciar", Method::Post, move |req| -> Result<()> {
        if let Err(e) = autenticar(&c, &req) {
            return responder_error(req, e);
        }
        responder_json(
            req,
            200,
            &json!({ "ok": true, "reinicio_ms": ota::RETARDO_REINICIO.as_millis() as u64 }),
        )?;
        c.centro.guardar();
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
            _ => Err(invalido(format!(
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
        return Err(invalido("el SSID no puede tener más de 32 bytes"));
    }
    if !clave.is_empty() && !(8..=63).contains(&clave.len()) {
        return Err(invalido("la clave Wi-Fi debe tener entre 8 y 63 caracteres (o ir vacía si la red es abierta)"));
    }
    Ok(())
}

/// Registra un POST con clave, lectura de cuerpo (≤ 2 KB) y JSON. `f` devuelve el estado que
/// se responde con 200.
fn post_json<T, F>(srv: &mut EspHttpServer<'static>, uri: &str, ctx: &Contexto, f: F) -> Result<()>
where
    T: DeserializeOwned,
    F: Fn(&Contexto, T) -> Result<Estado, ErrorApi> + Send + 'static,
{
    post_si(srv, uri, ctx, |_| Ok(()), f)
}

/// Como [`post_json`], pero solo en modo manual. Se comprueba antes que la clave a propósito:
/// las aplicaciones antiguas llaman a estas rutas con la key anterior, y contar esos intentos
/// como fallidos bloquearía los registros legítimos.
fn post_manual<T, F>(srv: &mut EspHttpServer<'static>, uri: &str, ctx: &Contexto, f: F) -> Result<()>
where
    T: DeserializeOwned,
    F: Fn(&Contexto, T) -> Result<Estado, ErrorApi> + Send + 'static,
{
    post_si(srv, uri, ctx, |ctx| ctx.centro.exigir_manual(), f)
}

fn post_si<T, F>(
    srv: &mut EspHttpServer<'static>,
    uri: &str,
    ctx: &Contexto,
    previo: fn(&Contexto) -> Result<(), ErrorApi>,
    f: F,
) -> Result<()>
where
    T: DeserializeOwned,
    F: Fn(&Contexto, T) -> Result<Estado, ErrorApi> + Send + 'static,
{
    let ctx = ctx.clone();
    srv.fn_handler(uri, Method::Post, move |mut req| -> Result<()> {
        let r = previo(&ctx)
            .and_then(|_| autenticar(&ctx, &req))
            .and_then(|_| leer_json::<T>(&mut req))
            .and_then(|p| f(&ctx, p));
        match r {
            Ok(estado) => responder_json(req, 200, &estado),
            Err(e) => responder_error(req, e),
        }
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// API v1: servidor central (docs/protocolo.md)

#[derive(Deserialize)]
struct PetClave {
    actual: Option<String>,
    nueva: String,
}

#[derive(Deserialize)]
struct PetManual {
    minutos: u32,
}

fn registrar_v1(srv: &mut EspHttpServer<'static>, ctx: &Contexto) -> Result<()> {
    let c = ctx.centro.clone();
    srv.ws_handler(protocolo::RUTA_WS, None, move |ws| c.atender_ws(ws))?;

    let c = ctx.clone();
    srv.fn_handler(protocolo::RUTA_INFO, Method::Get, move |req| -> Result<()> {
        responder_json(req, 200, &info_v1(&c))
    })?;

    let c = ctx.clone();
    srv.fn_handler(protocolo::RUTA_INSTANTANEA, Method::Get, move |req| -> Result<()> {
        match autenticar_lectura(&c, &req) {
            Ok(()) => responder_json(req, 200, &c.centro.instantanea()),
            Err(e) => responder_error(req, e),
        }
    })?;

    // Sin `autenticar`: el registro trae la clave en el cuerpo y la valida el núcleo.
    let c = ctx.clone();
    srv.fn_handler(protocolo::RUTA_USUARIOS, Method::Post, move |mut req| -> Result<()> {
        match leer_json::<Registro>(&mut req).and_then(|r| c.centro.registrar(&r)) {
            Ok(()) => responder_json(req, 200, &json!({ "ok": true })),
            Err(e) => responder_error(req, e),
        }
    })?;

    let c = ctx.clone();
    srv.fn_handler("/api/v1/usuarios/*", Method::Delete, move |req| -> Result<()> {
        let id = req.uri().rsplit('/').next().unwrap_or_default().to_owned();
        match autenticar(&c, &req).and_then(|_| c.centro.eliminar(&id)) {
            Ok(()) => responder_json(req, 200, &json!({ "ok": true })),
            Err(e) => responder_error(req, e),
        }
    })?;

    // Definir la clave (solo si no hay) o cambiarla (con la actual).
    let c = ctx.clone();
    srv.fn_handler(protocolo::RUTA_CLAVE, Method::Post, move |mut req| -> Result<()> {
        let r = leer_json::<PetClave>(&mut req).and_then(|p| c.centro.cambiar_clave(p.actual.as_deref(), &p.nueva));
        match r {
            Ok(()) => responder_json(req, 200, &json!({ "ok": true })),
            Err(e) => responder_error(req, e),
        }
    })?;

    let c = ctx.clone();
    srv.fn_handler(protocolo::RUTA_MANUAL, Method::Post, move |mut req| -> Result<()> {
        let r = autenticar(&c, &req)
            .and_then(|_| leer_json::<PetManual>(&mut req))
            .and_then(|p| c.centro.fijar_manual(p.minutos));
        match r {
            Ok(()) => responder_json(req, 200, &json!({ "ok": true })),
            Err(e) => responder_error(req, e),
        }
    })?;
    Ok(())
}

fn info_v1(ctx: &Contexto) -> Info {
    let (reclamado, usuarios, conexiones) = ctx.centro.resumen();
    Info {
        producto: protocolo::PRODUCTO.into(),
        id: ctx.wifi.info().ssid_ap,
        protocolo: protocolo::VERSION,
        firmware: ota::VERSION.into(),
        reclamado,
        usuarios: usuarios as u8,
        conexiones: conexiones as u8,
        max_usuarios: MAX_USUARIOS as u8,
        max_conexiones: MAX_CONEXIONES as u8,
        uptime_s: crate::centro::ahora_ms() / 1000,
        memoria_libre: unsafe { sys::esp_get_free_heap_size() },
        memoria_minima: unsafe { sys::esp_get_minimum_free_heap_size() },
    }
}

// ---------------------------------------------------------------------------
// Autenticación: clave del dispositivo

fn credencial(req: &Req<'_, '_>) -> Option<String> {
    let bearer = || {
        let (esquema, valor) = req.header("Authorization")?.trim().split_once(' ')?;
        esquema.eq_ignore_ascii_case("bearer").then_some(valor)
    };
    req.header("X-API-Key").or_else(bearer).map(|c| c.trim().to_owned())
}

fn autenticar(ctx: &Contexto, req: &Req<'_, '_>) -> Result<(), ErrorApi> {
    match credencial(req) {
        Some(clave) => ctx.centro.verificar_clave(&clave),
        None if !ctx.centro.resumen().0 => {
            Err(ErrorApi::new(Codigo::SinReclamar, "el dispositivo todavía no tiene clave"))
        }
        None => Err(ErrorApi::new(Codigo::NoAutorizado, "falta la clave del dispositivo")),
    }
}

/// Para consultar a los usuarios basta con ser uno de ellos (`Bearer <id>:<token>`).
fn autenticar_lectura(ctx: &Contexto, req: &Req<'_, '_>) -> Result<(), ErrorApi> {
    if let Some((id, token)) = credencial(req).as_deref().and_then(|c| c.split_once(':')) {
        if ctx.centro.autenticar_usuario(id, token) {
            return Ok(());
        }
    }
    autenticar(ctx, req)
}

// ---------------------------------------------------------------------------
// Cuerpo y respuestas

fn leer_cuerpo(req: &mut Req<'_, '_>) -> Result<Vec<u8>, ErrorApi> {
    if let Some(largo) = req.header("Content-Length").and_then(|v| v.trim().parse::<usize>().ok()) {
        if largo > MAX_CUERPO {
            return Err(invalido(format!("el cuerpo supera {MAX_CUERPO} bytes")));
        }
    }
    let mut buf = vec![0u8; MAX_CUERPO + 1];
    let mut n = 0;
    loop {
        if n == buf.len() {
            return Err(invalido(format!("el cuerpo supera {MAX_CUERPO} bytes")));
        }
        match req.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) => return Err(invalido(format!("error leyendo el cuerpo: {e}"))),
        }
    }
    buf.truncate(n);
    Ok(buf)
}

fn leer_json<T: DeserializeOwned>(req: &mut Req<'_, '_>) -> Result<T, ErrorApi> {
    let cuerpo = leer_cuerpo(req)?;
    if cuerpo.is_empty() {
        return Err(invalido("falta el cuerpo JSON"));
    }
    serde_json::from_slice(&cuerpo).map_err(|e| invalido(format!("JSON inválido: {e}")))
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
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        426 => "Upgrade Required",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

fn responder_json<T: serde::Serialize + ?Sized>(req: Req<'_, '_>, status: u16, valor: &T) -> Result<()> {
    let cuerpo = serde_json::to_vec(valor)?;
    let mut resp = req.into_response(
        status,
        Some(razon(status)),
        &[("Content-Type", "application/json"), ("Cache-Control", "no-store"), CERRAR],
    )?;
    resp.write_all(&cuerpo)?;
    Ok(())
}

fn responder_error(req: Req<'_, '_>, e: ErrorApi) -> Result<()> {
    responder_json(req, e.codigo.http(), &e)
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
