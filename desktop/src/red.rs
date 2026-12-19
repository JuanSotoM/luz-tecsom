//! Comunicación con el ESP32: registro, sesión WebSocket, heartbeats y reconexión.
//!
//! Siempre es esta aplicación la que abre la conexión. Una sola tarea es dueña de todo el
//! estado de red; recibe [`Orden`]es y emite [`Aviso`]s.
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use futures_util::{SinkExt, StreamExt};
use luz_nucleo::protocolo::*;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::time::{MissedTickBehavior, interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::ajustes::{Ajustes, Dispositivo};
use crate::descubrimiento;
use crate::vista::{Aplicado, Conexion, Vista, aplicar};

const LIMITE_CONEXION: Duration = Duration::from_secs(5);
/// Sin respuesta a los latidos durante este tiempo, la conexión está muerta.
const LIMITE_SILENCIO: Duration = Duration::from_secs(25);
const LIMITE_CAMBIO: Duration = Duration::from_secs(6);
const ESPERA_MAXIMA: Duration = Duration::from_secs(30);
/// Si el reloj de pared avanzó esto más que el monótono, la computadora estuvo suspendida.
const SALTO_SUSPENSION: Duration = Duration::from_secs(5);
const MAX_RESPUESTA: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Campo {
    Nombre,
    Color,
    Libre,
    Multiple,
}

/// Datos del registro inicial (o de un cambio de dispositivo).
#[derive(Clone)]
pub struct DatosRegistro {
    pub direccion: String,
    pub clave: String,
    pub nombre: String,
    pub color: Color,
}

pub enum Orden {
    Buscar,
    Registrar(DatosRegistro),
    Nombre(String),
    Color(Campo, Color),
    /// Cerrar la sesión y terminar.
    Salir,
}

#[derive(Clone, Debug)]
pub enum Aviso {
    Vista(Box<Vista>),
    Encontrados(Vec<Dispositivo>),
    /// Resultado del registro; con éxito incluye los ajustes que hay que guardar.
    Registro(Result<Ajustes, String>),
    /// El ESP32 cambió de dirección: ajustes que hay que guardar.
    Reubicado(Ajustes),
    /// Confirmación o rechazo del servidor a un cambio de configuración.
    Cambio(Campo, Result<(), String>),
}

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Por qué terminó un intento o una sesión.
enum Fin {
    /// Se perdió la conexión o no se pudo abrir.
    Caida(String),
    /// La computadora despertó o cambió el dispositivo: reconectar sin esperar.
    Reintentar,
    /// El servidor respondió, pero no nos acepta.
    Rechazo(Codigo, String),
    Salir,
}

impl From<ErrorApi> for Fin {
    fn from(e: ErrorApi) -> Self {
        Fin::Rechazo(e.codigo, e.error)
    }
}

pub struct Red<F: Fn(Aviso)> {
    ajustes: Ajustes,
    ordenes: mpsc::UnboundedReceiver<Orden>,
    propio: watch::Receiver<Disponibilidad>,
    avisar: F,
    vista: Vista,
}

/// Ejecuta la comunicación hasta recibir [`Orden::Salir`].
pub async fn correr<F: Fn(Aviso)>(
    ajustes: Ajustes,
    ordenes: mpsc::UnboundedReceiver<Orden>,
    propio: watch::Receiver<Disponibilidad>,
    avisar: F,
) {
    let vista = Vista {
        conexion: if ajustes.dispositivo.is_some() {
            Conexion::Conectando
        } else {
            Conexion::SinConfigurar
        },
        mi_id: ajustes.id.clone(),
        propio: *propio.borrow(),
        datos: None,
    };
    Red {
        ajustes,
        ordenes,
        propio,
        avisar,
        vista,
    }
    .principal()
    .await;
}

impl<F: Fn(Aviso)> Red<F> {
    async fn principal(mut self) {
        let mut fallos: u32 = 0;
        self.publicar();
        loop {
            let Some(d) = self.ajustes.dispositivo.clone() else {
                // Sin dispositivo solo se puede esperar el registro.
                match self.esperar(None).await {
                    Fin::Salir => return,
                    _ => continue,
                }
            };
            let (fin, estuvo_conectado) = match self.abrir(&d).await {
                Ok(ws) => (self.sesion(ws).await, true),
                Err(fin) => (fin, false),
            };
            if estuvo_conectado {
                fallos = 0;
            }
            let pausa = match fin {
                Fin::Salir => return,
                Fin::Reintentar => {
                    self.conexion(Conexion::Conectando);
                    continue;
                }
                Fin::Caida(motivo) => {
                    tracing::warn!(direccion = %d.direccion, %motivo, fallos, "sin conexión");
                    self.conexion(Conexion::SinConexion(motivo));
                    let pausa = retroceso(fallos);
                    fallos = fallos.saturating_add(1);
                    pausa
                }
                Fin::Rechazo(codigo, texto) => {
                    tracing::error!(?codigo, %texto, "el dispositivo rechazó la conexión");
                    self.conexion(Conexion::Rechazado(texto));
                    ESPERA_MAXIMA * 2
                }
            };
            // Tras el segundo fallo, quizá cambió de IP.
            if fallos >= 2 && self.reubicar(&d).await {
                fallos = 0;
                continue;
            }
            if let Fin::Salir = self.esperar(Some(pausa)).await {
                return;
            }
        }
    }

    /// Espera `pausa` (o para siempre) atendiendo órdenes. Vuelve antes si hay que reconectar.
    async fn esperar(&mut self, pausa: Option<Duration>) -> Fin {
        let pausa = async move {
            match pausa {
                Some(p) => sleep(p).await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(pausa);
        loop {
            tokio::select! {
                () = &mut pausa => return Fin::Reintentar,
                r = self.propio.changed() => {
                    if r.is_err() {
                        return Fin::Salir;
                    }
                    self.actualizar_propio();
                }
                o = self.ordenes.recv() => match o {
                    None | Some(Orden::Salir) => return Fin::Salir,
                    Some(Orden::Buscar) => self.buscar().await,
                    Some(Orden::Registrar(r)) => if self.registrar(r).await { return Fin::Reintentar },
                    Some(Orden::Nombre(_)) => self.rechazar(Campo::Nombre),
                    Some(Orden::Color(c, _)) => self.rechazar(c),
                }
            }
        }
    }

    /// Comprueba que sea nuestro dispositivo, abre el WebSocket y obtiene la instantánea.
    async fn abrir(&mut self, d: &Dispositivo) -> Result<Ws, Fin> {
        let info = consultar_info(&d.direccion).await.map_err(Fin::Caida)?;
        if info.id != d.id {
            return Err(Fin::Caida(format!(
                "en {} respondió otro dispositivo ({})",
                d.direccion, info.id
            )));
        }
        comprobar_version(&info)?;

        let conf = WebSocketConfig::default()
            .max_message_size(Some(MAX_RESPUESTA))
            .max_frame_size(Some(MAX_RESPUESTA));
        let url = format!("ws://{}{RUTA_WS}", d.direccion);
        let conectar = tokio_tungstenite::connect_async_with_config(url, Some(conf), true);
        let (mut ws, _) = timeout(LIMITE_CONEXION, conectar)
            .await
            .map_err(|_| Fin::Caida("el dispositivo no respondió a tiempo".into()))?
            .map_err(|e| Fin::Caida(e.to_string()))?;
        // `borrow_and_update`: lo que se envía aquí es lo actual, no hay estados atrasados.
        let estado = *self.propio.borrow_and_update();
        self.vista.propio = estado;
        let hola = DeCliente::Hola {
            protocolo: VERSION,
            id: self.ajustes.id.clone(),
            token: self.ajustes.token.clone(),
            estado,
        };
        enviar(&mut ws, &hola).await?;
        match timeout(LIMITE_CONEXION, recibir(&mut ws)).await {
            Ok(Ok(DeServidor::Instantanea(i))) => {
                tracing::info!(dispositivo = %d.id, direccion = %d.direccion, rev = i.rev, "conectado");
                self.vista.datos = Some(i);
                self.conexion(Conexion::Conectado);
                Ok(ws)
            }
            Ok(Ok(DeServidor::Error { error, .. })) => Err(error.into()),
            Ok(Ok(_)) => Err(Fin::Caida("respuesta inesperada del dispositivo".into())),
            Ok(Err(fin)) => Err(fin),
            Err(_) => Err(Fin::Caida("el dispositivo no envió su estado".into())),
        }
    }

    async fn sesion(&mut self, mut ws: Ws) -> Fin {
        let mut pendientes: HashMap<u32, (Campo, Instant)> = HashMap::new();
        let fin = self.atender(&mut ws, &mut pendientes).await;
        // Lo que no llegó a confirmarse no se da por aplicado.
        for (campo, _) in pendientes.into_values() {
            self.rechazar(campo);
        }
        if let Fin::Salir | Fin::Reintentar = fin {
            let _ = timeout(Duration::from_secs(1), async {
                let _ = enviar(&mut ws, &DeCliente::Adios).await;
                let _ = ws.close(None).await;
            })
            .await;
        }
        fin
    }

    async fn atender(
        &mut self,
        ws: &mut Ws,
        pendientes: &mut HashMap<u32, (Campo, Instant)>,
    ) -> Fin {
        let mut latido = interval(Duration::from_secs(u64::from(LATIDO_S)));
        latido.set_missed_tick_behavior(MissedTickBehavior::Delay);
        latido.reset();
        let mut revision = interval(Duration::from_secs(2));
        revision.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut ultimo = Instant::now();
        let mut reloj = (Instant::now(), SystemTime::now());
        let mut n: u32 = 0;
        loop {
            let saliente = tokio::select! {
                m = recibir(ws) => {
                    ultimo = Instant::now();
                    match m {
                        Ok(m) => match self.procesar(m, pendientes) {
                            Ok(Some(m)) => m,
                            Ok(None) => continue,
                            Err(fin) => return fin,
                        },
                        Err(fin) => return fin,
                    }
                }
                _ = latido.tick() => {
                    if ultimo.elapsed() > LIMITE_SILENCIO {
                        return Fin::Caida("el dispositivo dejó de responder".into());
                    }
                    let dormida = reloj.1.elapsed().unwrap_or_default().saturating_sub(reloj.0.elapsed());
                    reloj = (Instant::now(), SystemTime::now());
                    if dormida > SALTO_SUSPENSION {
                        tracing::info!(segundos = dormida.as_secs(), "la computadora estuvo suspendida; se reconecta");
                        return Fin::Reintentar;
                    }
                    DeCliente::Estado { estado: *self.propio.borrow() }
                }
                // Solo hay algo que revisar mientras falte una confirmación.
                _ = revision.tick(), if !pendientes.is_empty() => {
                    let vencidos: Vec<u32> = pendientes
                        .iter()
                        .filter(|(_, (_, t))| t.elapsed() > LIMITE_CAMBIO)
                        .map(|(n, _)| *n)
                        .collect();
                    for n in vencidos {
                        if let Some((campo, _)) = pendientes.remove(&n) {
                            self.rechazar(campo);
                        }
                    }
                    continue;
                }
                r = self.propio.changed() => {
                    if r.is_err() {
                        return Fin::Salir;
                    }
                    self.actualizar_propio();
                    DeCliente::Estado { estado: self.vista.propio }
                }
                o = self.ordenes.recv() => {
                    n = n.wrapping_add(1);
                    let (campo, m) = match o {
                        None | Some(Orden::Salir) => return Fin::Salir,
                        Some(Orden::Buscar) => {
                            self.buscar().await;
                            continue;
                        }
                        Some(Orden::Registrar(r)) => {
                            if self.registrar(r).await {
                                return Fin::Reintentar;
                            }
                            continue;
                        }
                        Some(Orden::Nombre(nombre)) => {
                            (Campo::Nombre, DeCliente::Perfil { n, nombre: Some(nombre), color: None })
                        }
                        Some(Orden::Color(Campo::Libre, c)) => (Campo::Libre, self.global(n, Some(c), None)),
                        Some(Orden::Color(Campo::Multiple, c)) => (Campo::Multiple, self.global(n, None, Some(c))),
                        Some(Orden::Color(_, c)) => (Campo::Color, DeCliente::Perfil { n, nombre: None, color: Some(c) }),
                    };
                    pendientes.insert(n, (campo, Instant::now()));
                    m
                }
            };
            match timeout(LIMITE_CONEXION, enviar(ws, &saliente)).await {
                Ok(Ok(())) => {}
                Ok(Err(fin)) => return fin,
                Err(_) => return Fin::Caida("el dispositivo no acepta datos".into()),
            }
        }
    }

    fn global(&self, n: u32, libre: Option<Color>, multiple: Option<Color>) -> DeCliente {
        let version = self.vista.datos.as_ref().map_or(0, |d| d.global.version);
        DeCliente::Global {
            n,
            version,
            libre,
            multiple,
        }
    }

    /// Procesa un mensaje. Devuelve lo que haya que responder.
    fn procesar(
        &mut self,
        m: DeServidor,
        pendientes: &mut HashMap<u32, (Campo, Instant)>,
    ) -> Result<Option<DeCliente>, Fin> {
        let Some(datos) = self.vista.datos.as_mut() else {
            return Err(Fin::Caida("sesión sin estado inicial".into()));
        };
        match m {
            DeServidor::Instantanea(i) => {
                *datos = i;
                self.publicar();
            }
            DeServidor::Cambio(c) => match aplicar(datos, c) {
                Aplicado::Si => self.publicar(),
                Aplicado::Repetido => {}
                Aplicado::Hueco => {
                    tracing::warn!("se perdió un evento; se pide el estado completo");
                    return Ok(Some(DeCliente::Sincronizar));
                }
            },
            DeServidor::Latido { rev } if rev != datos.rev => {
                tracing::warn!(
                    rev,
                    local = datos.rev,
                    "revisión distinta; se pide el estado completo"
                );
                return Ok(Some(DeCliente::Sincronizar));
            }
            DeServidor::Latido { .. } => {}
            DeServidor::Ok { n } => {
                if let Some((campo, _)) = pendientes.remove(&n) {
                    (self.avisar)(Aviso::Cambio(campo, Ok(())));
                }
            }
            DeServidor::Error { n: Some(n), error } => {
                if let Some((campo, _)) = pendientes.remove(&n) {
                    (self.avisar)(Aviso::Cambio(campo, Err(error.error)));
                }
            }
            DeServidor::Error { n: None, error } => return Err(error.into()),
        }
        Ok(None)
    }

    /// Registra este equipo. Solo si el dispositivo lo acepta se sustituye el anterior.
    async fn registrar(&mut self, r: DatosRegistro) -> bool {
        let ajustes = self.ajustes.clone();
        let resultado = match en_hilo(move || registrar(ajustes, r)).await {
            Ok(a) => {
                self.ajustes = a.clone();
                self.vista.mi_id = a.id.clone();
                self.vista.datos = None;
                Ok(a)
            }
            Err(e) => Err(e),
        };
        let aceptado = resultado.is_ok();
        (self.avisar)(Aviso::Registro(resultado));
        aceptado
    }

    async fn buscar(&self) {
        let r =
            en_hilo(|| descubrimiento::buscar(Duration::from_secs(2)).map_err(|e| e.to_string()))
                .await;
        let hallados = r.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "falló la búsqueda de dispositivos");
            Vec::new()
        });
        tracing::info!(cantidad = hallados.len(), "búsqueda de dispositivos");
        (self.avisar)(Aviso::Encontrados(hallados));
    }

    /// Busca el mismo dispositivo en otra dirección.
    async fn reubicar(&mut self, d: &Dispositivo) -> bool {
        let r =
            en_hilo(|| descubrimiento::buscar(Duration::from_secs(1)).map_err(|e| e.to_string()))
                .await;
        let nuevo = r
            .unwrap_or_default()
            .into_iter()
            .find(|h| h.id == d.id && h.direccion != d.direccion);
        let Some(nuevo) = nuevo else { return false };
        tracing::info!(antes = %d.direccion, ahora = %nuevo.direccion, "el dispositivo cambió de dirección");
        self.ajustes.dispositivo = Some(nuevo);
        (self.avisar)(Aviso::Reubicado(self.ajustes.clone()));
        true
    }

    fn rechazar(&self, campo: Campo) {
        (self.avisar)(Aviso::Cambio(
            campo,
            Err("sin conexión con el dispositivo; no se guardó".into()),
        ));
    }

    fn actualizar_propio(&mut self) {
        self.vista.propio = *self.propio.borrow_and_update();
        self.publicar();
    }

    fn conexion(&mut self, c: Conexion) {
        if self.vista.conexion != c {
            self.vista.conexion = c;
        }
        self.publicar();
    }

    fn publicar(&self) {
        (self.avisar)(Aviso::Vista(Box::new(self.vista.clone())));
    }
}

/// 1, 2, 4… hasta 30 s, con ±25 % de azar para que no reconecten todos a la vez.
fn retroceso(fallos: u32) -> Duration {
    let base = Duration::from_secs(1 << fallos.min(5)).min(ESPERA_MAXIMA);
    let mut b = [0u8; 1];
    let _ = getrandom::fill(&mut b);
    base.mul_f32(0.75 + f32::from(b[0]) / 510.0)
}

async fn enviar(ws: &mut Ws, m: &DeCliente) -> Result<(), Fin> {
    let texto = serde_json::to_string(m).map_err(|e| Fin::Caida(e.to_string()))?;
    ws.send(Message::text(texto))
        .await
        .map_err(|e| Fin::Caida(e.to_string()))
}

/// Siguiente mensaje de la aplicación. Se puede cancelar sin perder datos.
async fn recibir(ws: &mut Ws) -> Result<DeServidor, Fin> {
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(t))) => {
                return serde_json::from_str(&t)
                    .map_err(|e| Fin::Caida(format!("respuesta inválida: {e}")));
            }
            Some(Ok(Message::Close(_))) | None => {
                return Err(Fin::Caida("el dispositivo cerró la conexión".into()));
            }
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(Fin::Caida(e.to_string())),
        }
    }
}

// ----- HTTP (solo para identificar el dispositivo y registrarse) ----------------------------

async fn en_hilo<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

fn agente() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(LIMITE_CONEXION))
        .http_status_as_error(false)
        .proxy(None) // el dispositivo está en la red local
        .build()
        .into()
}

fn leer<T: serde::de::DeserializeOwned>(
    r: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T, ErrorHttp> {
    let mut r = r.map_err(|e| ErrorHttp::Red(e.to_string()))?;
    let exito = r.status().is_success();
    let texto = r
        .body_mut()
        .with_config()
        .limit(MAX_RESPUESTA as u64)
        .read_to_string()
        .map_err(|e| ErrorHttp::Red(e.to_string()))?;
    if exito {
        serde_json::from_str(&texto)
            .map_err(|_| ErrorHttp::Red("no es un dispositivo Luzly compatible".into()))
    } else {
        Err(match serde_json::from_str::<ErrorApi>(&texto) {
            Ok(e) => ErrorHttp::Api(e),
            Err(_) => ErrorHttp::Red(format!(
                "no es un dispositivo Luzly compatible (HTTP {})",
                r.status()
            )),
        })
    }
}

enum ErrorHttp {
    Red(String),
    Api(ErrorApi),
}

impl From<ErrorHttp> for String {
    fn from(e: ErrorHttp) -> Self {
        match e {
            ErrorHttp::Red(t) => t,
            ErrorHttp::Api(e) => e.error,
        }
    }
}

fn info(direccion: &str) -> Result<Info, String> {
    let i: Info = leer(
        agente()
            .get(format!("http://{direccion}{RUTA_INFO}"))
            .call(),
    )?;
    if i.producto != PRODUCTO {
        return Err("ese equipo no es un dispositivo Luzly".into());
    }
    Ok(i)
}

async fn consultar_info(direccion: &str) -> Result<Info, String> {
    let d = direccion.to_owned();
    en_hilo(move || info(&d)).await
}

fn comprobar_version(i: &Info) -> Result<(), ErrorApi> {
    if i.protocolo == VERSION {
        return Ok(());
    }
    let que = if i.protocolo > VERSION {
        "esta aplicación"
    } else {
        "el firmware del dispositivo"
    };
    Err(ErrorApi::new(
        Codigo::ProtocoloIncompatible,
        format!("versiones incompatibles: hay que actualizar {que}"),
    ))
}

/// Quita el esquema y la barra final que alguien pegue desde el navegador.
pub fn normalizar_direccion(d: &str) -> Option<String> {
    let d = d.trim();
    let d = d.strip_prefix("http://").unwrap_or(d).trim_end_matches('/');
    let valida = !d.is_empty()
        && d.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]_".contains(&b));
    valida.then(|| d.to_owned())
}

fn registrar(mut ajustes: Ajustes, r: DatosRegistro) -> Result<Ajustes, String> {
    let direccion = normalizar_direccion(&r.direccion).ok_or("la dirección no es válida")?;
    let nombre = validar_nombre(&r.nombre).map_err(|e| e.error)?;
    let i = info(&direccion)?;
    comprobar_version(&i).map_err(|e| e.error)?;
    let largo = r.clave.chars().count();
    if !i.reclamado && !(MIN_CLAVE..=MAX_CLAVE).contains(&largo) {
        return Err(format!(
            "esta luz aún no tiene clave: elige una de {MIN_CLAVE} a {MAX_CLAVE} caracteres y compártela con tu equipo"
        ));
    }
    let pedir = |a: &Ajustes| {
        let cuerpo = Registro {
            protocolo: VERSION,
            id: a.id.clone(),
            token: a.token.clone(),
            nombre: nombre.clone(),
            color: r.color,
            clave: r.clave.clone(),
        };
        leer::<serde_json::Value>(
            agente()
                .post(format!("http://{direccion}{RUTA_USUARIOS}"))
                .send_json(&cuerpo),
        )
    };
    match pedir(&ajustes) {
        Ok(_) => {}
        // Ese identificador ya es de otro registro (ajustes copiados): usar una identidad nueva.
        Err(ErrorHttp::Api(e)) if e.codigo == Codigo::IdEnUso => {
            ajustes = Ajustes::nuevos().map_err(|e| e.to_string())?;
            pedir(&ajustes)?;
        }
        Err(e) => return Err(e.into()),
    }
    tracing::info!(dispositivo = %i.id, %direccion, "equipo registrado");
    ajustes.dispositivo = Some(Dispositivo {
        id: i.id,
        direccion,
    });
    Ok(ajustes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direcciones() {
        for (entra, sale) in [
            (" http://luz.local/ ", Some("luz.local")),
            ("192.168.1.40", Some("192.168.1.40")),
            ("10.0.0.2:8080", Some("10.0.0.2:8080")),
            ("", None),
            ("luz.local/api", None),
            ("a b", None),
        ] {
            assert_eq!(normalizar_direccion(entra).as_deref(), sale, "{entra}");
        }
    }

    #[test]
    fn el_retroceso_crece_y_tiene_tope() {
        assert!(retroceso(0) <= Duration::from_millis(1250));
        assert!(retroceso(3) >= Duration::from_secs(6));
        assert!(retroceso(u32::MAX) <= ESPERA_MAXIMA.mul_f32(1.26));
    }
}
