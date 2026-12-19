//! Une el servidor central (`luz_nucleo::servidor`, lógica pura) con el ESP32: conexiones
//! WebSocket, luz y NVS.
//!
//! Regla de hilos: `EspHttpWsDetachedSender::send` espera a la tarea de `esp_http_server`,
//! así que no se puede llamar desde un handler HTTP ni con [`Interno`] bloqueado (la tarea
//! podría estar esperando ese mismo candado). Por eso los handlers solo encolan, con el
//! candado tomado para conservar el orden de las revisiones, y envía el hilo `difusor`.
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use esp_idf_svc::http::server::ws::{EspHttpWsConnection, EspHttpWsDetachedSender};
use esp_idf_svc::sys;
use esp_idf_svc::ws::FrameType;
use log::{debug, info, warn};
use luz_nucleo::protocolo::{Codigo, ErrorApi, Instantanea, MAX_MENSAJE, Registro};
use luz_nucleo::servidor::{Canal, Salida, Servidor};

use crate::config::{ConfigCompartida, bloquear};
use crate::estado::{Estado, EstadoCompartido};
use crate::luz;

/// Envíos pendientes como máximo. Si se llena, se descartan: el cliente nota el hueco de
/// revisiones y pide una instantánea.
const COLA: usize = 64;
/// Guardar cuando la configuración lleva un tic sin cambiar, o a los 5 tics como mucho.
const MAX_TICS_SIN_GUARDAR: u32 = 5;
const REINTENTO_CIERRE_MS: u64 = 3_000;
/// Tras una OTA fallida, margen para que los clientes vuelvan a reportarse.
const MARGEN_TRAS_PAUSA_MS: u64 = 15_000;

struct Socket {
    canal: Canal,
    fd: i32,
    emisor: EspHttpWsDetachedSender,
    /// Cuándo se pidió cerrarlo. Se ignora lo que llegue hasta que el servidor HTTP lo
    /// confirme; si no lo hace en [`REINTENTO_CIERRE_MS`], se vuelve a pedir.
    cerrando: Option<u64>,
}

struct Interno {
    servidor: Servidor,
    sockets: Vec<Socket>,
    siguiente: Canal,
}

enum Orden {
    Enviar(Vec<EspHttpWsDetachedSender>, String),
    Cerrar(EspHttpWsDetachedSender),
}

pub struct Centro {
    interno: Mutex<Interno>,
    estado: EstadoCompartido,
    cola: SyncSender<Orden>,
    /// `httpd_handle_t` como entero; 0 hasta el primer WebSocket.
    httpd: AtomicUsize,
    config: ConfigCompartida,
    /// `version_datos` de lo último que se escribió en NVS.
    guardada: AtomicU32,
    /// Hasta esta hora no vencen sesiones (la OTA ocupa la tarea que atiende los latidos).
    pausa_hasta: Mutex<u64>,
}

pub type CentroCompartido = Arc<Centro>;

/// Milisegundos desde el arranque.
pub fn ahora_ms() -> u64 {
    (unsafe { sys::esp_timer_get_time() } / 1000) as u64
}

fn exigir_manual(i: &Interno) -> Result<(), ErrorApi> {
    if i.servidor.general().manual {
        return Ok(());
    }
    Err(ErrorApi::new(
        Codigo::ModoAutomatico,
        "la luz está en modo automático; activa antes el modo manual (POST /api/v1/manual)",
    ))
}

/// Lee una trama de texto completa. `None` si es de otro tipo, está vacía, fragmentada, es
/// demasiado larga o falla la lectura: en todos esos casos hay que cerrar la conexión, porque
/// puede quedar a medio leer.
///
/// No usa `EspHttpWsConnection::recv`: con una trama vacía, esa función lee dos veces la
/// cabecera y deja al servidor entero esperando un byte que no llega.
fn recibir_texto<'b>(ws: &EspHttpWsConnection, buf: &'b mut [u8]) -> Option<&'b str> {
    let EspHttpWsConnection::Receiving(_, req, _) = ws else { return None };
    let mut trama = sys::httpd_ws_frame_t::default();
    // SAFETY: `req` es la petición en curso de esta tarea. Con tamaño 0 solo se lee la
    // cabecera, que rellena `trama`.
    if unsafe { sys::httpd_ws_recv_frame(*req, &mut trama, 0) } != sys::ESP_OK {
        return None;
    }
    let completa = trama.type_ == sys::httpd_ws_type_t_HTTPD_WS_TYPE_TEXT && trama.final_;
    if !completa || trama.len == 0 || trama.len > buf.len() {
        return None;
    }
    trama.payload = buf.as_mut_ptr();
    // SAFETY: `payload` apunta a `buf`, que tiene al menos `trama.len` bytes.
    if unsafe { sys::httpd_ws_recv_frame(*req, &mut trama, trama.len) } != sys::ESP_OK {
        return None;
    }
    std::str::from_utf8(&buf[..trama.len]).ok()
}

impl Centro {
    /// Carga lo guardado, aplica la luz inicial y lanza los hilos `difusor` y `centro`.
    pub fn iniciar(config: ConfigCompartida, estado: EstadoCompartido) -> Result<CentroCompartido> {
        let mut azar = [0u8; 16];
        // SAFETY: escribe exactamente `azar.len()` bytes en un buffer propio.
        unsafe { sys::esp_fill_random(azar.as_mut_ptr().cast(), azar.len()) };
        let (servidor, ilegibles) = Servidor::cargar(&bloquear(&config).leer_nucleo()?, azar);
        for clave in ilegibles {
            warn!("centro: entrada \"{clave}\" ilegible en NVS; se ignora");
        }
        info!("centro: {} usuarios registrados, reclamado={}", servidor.num_usuarios(), servidor.reclamado());

        let version = servidor.version_datos();
        let (cola, pendientes) = sync_channel(COLA);
        let centro = Arc::new(Self {
            interno: Mutex::new(Interno { servidor, sockets: Vec::new(), siguiente: 1 }),
            estado,
            cola,
            httpd: AtomicUsize::new(0),
            config,
            guardada: AtomicU32::new(version),
            pausa_hasta: Mutex::new(0),
        });
        centro.aplicar_luz(&bloquear(&centro.interno).servidor);

        let c = centro.clone();
        std::thread::Builder::new()
            .name("difusor".into())
            .stack_size(5120)
            .spawn(move || c.difundir(pendientes))?;
        let c = centro.clone();
        std::thread::Builder::new()
            .name("centro".into())
            .stack_size(6144)
            .spawn(move || c.vigilar())?;
        Ok(centro)
    }

    // ----- WebSocket (tarea de esp_http_server) ---------------------------------------------

    pub fn atender_ws(&self, ws: &mut EspHttpWsConnection) -> Result<()> {
        let fd = ws.session();
        if ws.is_closed() {
            let mut i = bloquear(&self.interno);
            if let Some(p) = i.sockets.iter().position(|s| s.fd == fd) {
                let canal = i.sockets.remove(p).canal;
                i.servidor.cerrado(canal);
                debug!("centro: canal {canal} cerrado");
            }
            return Ok(());
        }
        if let EspHttpWsConnection::New(h, _) | EspHttpWsConnection::Receiving(h, _, _) = ws {
            self.httpd.store(*h as usize, Ordering::Relaxed);
        }

        // La conexión puede llegar sin aviso previo (según la versión de ESP-IDF).
        let existente = bloquear(&self.interno).sockets.iter().find(|s| s.fd == fd).map(|s| (s.canal, s.cerrando.is_some()));
        let (canal, cerrando) = match existente {
            Some(x) => x,
            None => {
                let emisor = ws.create_detached_sender()?;
                let mut i = bloquear(&self.interno);
                let canal = i.siguiente;
                i.siguiente = i.siguiente.wrapping_add(1);
                i.sockets.push(Socket { canal, fd, emisor, cerrando: None });
                let salida = i.servidor.abrir(canal, ahora_ms());
                let rechazado = salida.cerrar.contains(&canal);
                self.despachar(&mut i, salida);
                (canal, rechazado)
            }
        };
        if ws.is_new() {
            return Ok(());
        }

        let mut buf = [0u8; MAX_MENSAJE];
        let texto = recibir_texto(ws, &mut buf);
        if cerrando {
            return Ok(());
        }
        let mut i = bloquear(&self.interno);
        let salida = i.servidor.recibir(canal, texto.unwrap_or(""), ahora_ms());
        self.despachar(&mut i, salida);
        Ok(())
    }

    // ----- Operaciones para la API HTTP -----------------------------------------------------

    pub fn verificar_clave(&self, clave: &str) -> Result<(), ErrorApi> {
        bloquear(&self.interno).servidor.verificar_clave(clave, ahora_ms())
    }

    pub fn cambiar_clave(&self, actual: Option<&str>, nueva: &str) -> Result<(), ErrorApi> {
        bloquear(&self.interno).servidor.cambiar_clave(actual, nueva, ahora_ms())
    }

    /// Recuperación desde la consola serial (exige acceso físico).
    pub fn olvidar_clave(&self) {
        bloquear(&self.interno).servidor.olvidar_clave();
    }

    pub fn autenticar_usuario(&self, id: &str, token: &str) -> bool {
        bloquear(&self.interno).servidor.autenticar(id, token)
    }

    pub fn registrar(&self, r: &Registro) -> Result<(), ErrorApi> {
        self.operar(|s| s.registrar(r, ahora_ms()))
    }

    pub fn eliminar(&self, id: &str) -> Result<(), ErrorApi> {
        self.operar(|s| s.eliminar(id))
    }

    pub fn fijar_manual(&self, minutos: u32) -> Result<(), ErrorApi> {
        self.operar(|s| s.fijar_manual(minutos, ahora_ms()))
    }

    pub fn instantanea(&self) -> Instantanea {
        bloquear(&self.interno).servidor.instantanea(ahora_ms())
    }

    /// (reclamado, usuarios registrados, conexiones abiertas)
    pub fn resumen(&self) -> (bool, usize, usize) {
        let i = bloquear(&self.interno);
        (i.servidor.reclamado(), i.servidor.num_usuarios(), i.servidor.num_conexiones())
    }

    pub fn exigir_manual(&self) -> Result<(), ErrorApi> {
        exigir_manual(&bloquear(&self.interno))
    }

    /// Cambia la luz a mano. Solo en modo manual: fuera de él, la luz es del estado general.
    pub fn modificar_manual(&self, cambio: impl FnOnce(&mut Estado)) -> Result<Estado, ErrorApi> {
        // El candado se conserva para que el modo no cambie entre comprobar y escribir.
        let i = bloquear(&self.interno);
        exigir_manual(&i)?;
        let mut e = bloquear(&self.estado);
        cambio(&mut e);
        Ok(e.clone())
    }

    /// Brillo del modo automático (persistente). En modo manual afecta además a lo que se ve.
    pub fn fijar_brillo(&self, brillo: u8) -> Estado {
        let mut i = bloquear(&self.interno);
        i.servidor.fijar_brillo(brillo);
        self.aplicar_luz(&i.servidor);
        let mut e = bloquear(&self.estado);
        e.brillo = brillo;
        e.clone()
    }

    // ----- Interno --------------------------------------------------------------------------

    fn operar(&self, f: impl FnOnce(&mut Servidor) -> Result<Salida, ErrorApi>) -> Result<(), ErrorApi> {
        let mut i = bloquear(&self.interno);
        let salida = f(&mut i.servidor)?;
        self.despachar(&mut i, salida);
        Ok(())
    }

    /// Encola envíos y cierres, y refleja el estado general en la luz.
    fn despachar(&self, i: &mut Interno, salida: Salida) {
        for envio in salida.envios {
            let destinos: Vec<_> = i
                .sockets
                .iter()
                .filter(|s| s.cerrando.is_none() && envio.canales.contains(&s.canal))
                .map(|s| s.emisor.clone())
                .collect();
            self.encolar(Orden::Enviar(destinos, envio.texto));
        }
        for canal in salida.cerrar {
            if let Some(s) = i.sockets.iter_mut().find(|s| s.canal == canal) {
                s.cerrando = Some(ahora_ms());
                self.encolar(Orden::Cerrar(s.emisor.clone()));
            }
        }
        self.aplicar_luz(&i.servidor);
    }

    fn encolar(&self, orden: Orden) {
        if self.cola.try_send(orden).is_err() {
            warn!("centro: cola de envíos llena; se descarta un mensaje");
        }
    }

    fn aplicar_luz(&self, servidor: &Servidor) {
        let general = servidor.general();
        if general.manual {
            return;
        }
        let nuevo = luz::automatica(&general, servidor.brillo());
        let mut actual = bloquear(&self.estado);
        if *actual != nuevo {
            info!("centro: luz {:?}, {} en junta, color {:?}", general.estado, general.en_junta, general.color);
            *actual = nuevo;
        }
    }

    fn cerrar_socket(&self, emisor: &EspHttpWsDetachedSender) {
        let h = self.httpd.load(Ordering::Relaxed);
        if h != 0 && !emisor.is_closed() {
            // SAFETY: `h` es el servidor HTTP, que vive hasta el apagado; la llamada solo
            // encola el cierre y tolera descriptores que ya no existen.
            unsafe { sys::httpd_sess_trigger_close(h as sys::httpd_handle_t, emisor.session()) };
        }
    }

    fn difundir(&self, pendientes: Receiver<Orden>) {
        for orden in pendientes {
            match orden {
                Orden::Enviar(destinos, texto) => {
                    for mut d in destinos {
                        if let Err(e) = d.send(FrameType::Text(false), texto.as_bytes()) {
                            debug!("centro: envío fallido al socket {}: {e}", d.session());
                            self.cerrar_socket(&d);
                        }
                    }
                }
                Orden::Cerrar(d) => self.cerrar_socket(&d),
            }
        }
    }

    /// Escribe en NVS lo que falte. Hay que llamarla antes de reiniciar.
    pub fn guardar(&self) {
        // Primero `config`, que serializa a quienes guardan; después se toma la foto.
        let mut config = bloquear(&self.config);
        let (version, entradas) = {
            let i = bloquear(&self.interno);
            (i.servidor.version_datos(), i.servidor.entradas())
        };
        if version == self.guardada.load(Ordering::Relaxed) {
            return;
        }
        match config.guardar_nucleo(&entradas) {
            Ok(n) => {
                self.guardada.store(version, Ordering::Relaxed);
                info!("centro: configuración guardada ({n} entradas escritas)");
            }
            Err(e) => warn!("centro: no se pudo guardar la configuración: {e:?}"),
        }
    }

    /// Suspende o reanuda el vencimiento de sesiones mientras dura una OTA.
    pub fn pausar_vencimiento(&self, pausa: bool) {
        *bloquear(&self.pausa_hasta) = if pausa { u64::MAX } else { ahora_ms() + MARGEN_TRAS_PAUSA_MS };
    }

    /// Vence sesiones cada segundo y guarda la configuración cuando cambia. Ni los latidos ni
    /// los estados escriben en la flash.
    fn vigilar(&self) {
        let mut vista = self.guardada.load(Ordering::Relaxed);
        let mut espera = 0;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let version = {
                let ahora = ahora_ms();
                let mut i = bloquear(&self.interno);
                if ahora >= *bloquear(&self.pausa_hasta) {
                    let salida = i.servidor.tic(ahora);
                    self.despachar(&mut i, salida);
                }
                for s in &mut i.sockets {
                    if s.cerrando.is_some_and(|t| ahora.saturating_sub(t) >= REINTENTO_CIERRE_MS) {
                        s.cerrando = Some(ahora);
                        self.encolar(Orden::Cerrar(s.emisor.clone()));
                    }
                }
                i.servidor.version_datos()
            };
            if version == self.guardada.load(Ordering::Relaxed) {
                espera = 0;
                continue;
            }
            let estable = version == vista;
            vista = version;
            espera += 1;
            if estable || espera >= MAX_TICS_SIN_GUARDAR {
                // Si falla, se reintenta a los pocos segundos, no en cada tic.
                vista = version.wrapping_sub(1);
                espera = 0;
                self.guardar();
            }
        }
    }
}
