//! Servidor central: única fuente de verdad. Lógica pura, sin E/S.
//!
//! Quien lo usa (firmware o simulador de pruebas) entrega mensajes y la hora monótona en
//! milisegundos, y recibe en [`Salida`] qué enviar y qué conexiones cerrar. Un «canal» es una
//! conexión WebSocket, identificada por un número que elige quien llama y que no se reutiliza.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::protocolo::*;

/// Una conexión que no se autentica en este tiempo se cierra.
const LIMITE_HOLA_MS: u64 = 5_000;
/// Cubeta de solicitudes por conexión: ráfaga y reposición por segundo.
const RAFAGA: u32 = 30;
const REPOSICION_MS: u64 = 200;
/// Conexiones que pueden estar sin identificar a la vez, además de las autenticadas.
const MAX_SIN_IDENTIFICAR: usize = 2;
/// Intentos fallidos de clave antes del bloqueo temporal.
const MAX_FALLOS: u32 = 5;
const BLOQUEO_MS: u64 = 60_000;
pub const MAX_MANUAL_MIN: u32 = 60;

const COLOR_LIBRE: Color = Color([255, 255, 255]);
const COLOR_MULTIPLE: Color = Color([255, 0, 0]);

pub type Canal = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envio {
    pub canales: Vec<Canal>,
    pub texto: String,
}

/// Lo que hay que hacer tras una operación: primero los envíos, en orden; después los cierres.
#[derive(Debug, Default)]
#[must_use]
pub struct Salida {
    pub envios: Vec<Envio>,
    pub cerrar: Vec<Canal>,
}

/// Par clave/valor persistente. Las claves caben en NVS (≤ 15 caracteres).
pub type Entrada = (String, String);

#[derive(Serialize, Deserialize)]
struct ClaveGuardada {
    sal: String,
    hash: String,
}

#[derive(Serialize, Deserialize)]
struct UsuarioGuardado {
    id: String,
    nombre: String,
    color: Color,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct GlobalGuardado {
    #[serde(flatten)]
    global: Global,
    brillo: u8,
}

struct Cuenta {
    /// Posición fija en el almacenamiento: cambiar a un usuario reescribe solo su entrada.
    ranura: u8,
    id: String,
    nombre: String,
    color: Color,
    token_hash: String,
    // --- Solo en RAM ---
    estado: EstadoUsuario,
    visto_ms: Option<u64>,
    canal: Option<Canal>,
}

struct Conexion {
    canal: Canal,
    /// `None` hasta que se autentica.
    usuario: Option<String>,
    abierta_ms: u64,
    fichas: u32,
    repuesta_ms: u64,
}

pub struct Servidor {
    cuentas: Vec<Cuenta>,
    conexiones: Vec<Conexion>,
    global: Global,
    brillo: u8,
    clave: Option<ClaveGuardada>,
    sal_nueva: String,
    fallos: u32,
    /// Hash de la última clave errónea: repetirla no es adivinar.
    ultima_erronea: String,
    bloqueado_hasta_ms: u64,
    manual_hasta_ms: Option<u64>,
    general: General,
    arranque: u32,
    rev: u32,
    version_datos: u32,
}

fn hash(partes: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in partes {
        h.update(p.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Comparación sin salida temprana.
fn iguales(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn error<T>(codigo: Codigo, texto: impl Into<String>) -> Result<T, ErrorApi> {
    Err(ErrorApi::new(codigo, texto))
}

fn json(m: &DeServidor) -> String {
    // Tipos propios sin mapas ni flotantes: serializarlos no puede fallar.
    serde_json::to_string(m).unwrap_or_default()
}

impl Salida {
    fn a(&mut self, canal: Canal, m: &DeServidor) {
        self.envios.push(Envio {
            canales: vec![canal],
            texto: json(m),
        });
    }
}

impl Servidor {
    /// Reconstruye la configuración guardada. Nadie queda conectado: los estados se rehacen
    /// conforme los clientes vuelven. `azar` son 16 bytes aleatorios.
    ///
    /// Devuelve también las claves de las entradas ilegibles, que se ignoran.
    pub fn cargar(entradas: &[Entrada], azar: [u8; 16]) -> (Self, Vec<String>) {
        let mut s = Self {
            cuentas: Vec::new(),
            conexiones: Vec::new(),
            global: Global {
                libre: COLOR_LIBRE,
                multiple: COLOR_MULTIPLE,
                version: 1,
            },
            brillo: 255,
            clave: None,
            sal_nueva: azar[4..].iter().map(|b| format!("{b:02x}")).collect(),
            fallos: 0,
            ultima_erronea: String::new(),
            bloqueado_hasta_ms: 0,
            manual_hasta_ms: None,
            general: General {
                estado: EstadoGeneral::SinUsuarios,
                en_junta: 0,
                color: None,
                manual: false,
            },
            arranque: u32::from_le_bytes([azar[0], azar[1], azar[2], azar[3]]),
            rev: 1,
            version_datos: 0,
        };
        let mut ilegibles = Vec::new();
        for (clave, valor) in entradas {
            let leida = match clave.as_str() {
                "n_global" => serde_json::from_str::<GlobalGuardado>(valor).map(|g| {
                    s.global = g.global;
                    s.brillo = g.brillo;
                }),
                "n_clave" => serde_json::from_str(valor).map(|c| s.clave = Some(c)),
                _ => match clave.strip_prefix("n_u").and_then(|r| r.parse().ok()) {
                    Some(ranura) if usize::from(ranura) < MAX_USUARIOS => {
                        serde_json::from_str::<UsuarioGuardado>(valor).map(|u| {
                            s.cuentas.push(Cuenta {
                                ranura,
                                id: u.id,
                                nombre: u.nombre,
                                color: u.color,
                                token_hash: u.token,
                                estado: EstadoUsuario::Desconectado,
                                visto_ms: None,
                                canal: None,
                            });
                        })
                    }
                    _ => continue,
                },
            };
            if leida.is_err() {
                ilegibles.push(clave.clone());
            }
        }
        s.cuentas.sort_by_key(|c| c.ranura);
        (s, ilegibles)
    }

    /// Claves que puede llegar a usar [`Self::entradas`].
    pub fn claves() -> Vec<String> {
        let mut v = vec!["n_global".to_owned(), "n_clave".to_owned()];
        v.extend((0..MAX_USUARIOS).map(|i| format!("n_u{i:02}")));
        v
    }

    /// Todo lo que debe sobrevivir a un reinicio.
    pub fn entradas(&self) -> Vec<Entrada> {
        fn texto<T: Serialize>(v: &T) -> String {
            serde_json::to_string(v).unwrap_or_default()
        }
        let mut v = vec![(
            "n_global".to_owned(),
            texto(&GlobalGuardado {
                global: self.global,
                brillo: self.brillo,
            }),
        )];
        if let Some(c) = &self.clave {
            v.push(("n_clave".to_owned(), texto(c)));
        }
        for c in &self.cuentas {
            let u = UsuarioGuardado {
                id: c.id.clone(),
                nombre: c.nombre.clone(),
                color: c.color,
                token: c.token_hash.clone(),
            };
            v.push((format!("n_u{:02}", c.ranura), texto(&u)));
        }
        v
    }

    /// Cambia cuando [`Self::entradas`] cambia. Los latidos y los estados no la tocan.
    pub fn version_datos(&self) -> u32 {
        self.version_datos
    }

    pub fn general(&self) -> General {
        self.general
    }

    pub fn brillo(&self) -> u8 {
        self.brillo
    }

    pub fn reclamado(&self) -> bool {
        self.clave.is_some()
    }

    pub fn num_usuarios(&self) -> usize {
        self.cuentas.len()
    }

    pub fn num_conexiones(&self) -> usize {
        self.conexiones.len()
    }

    // ----- Clave del dispositivo ------------------------------------------------------------

    /// Comprueba la clave del dispositivo, con bloqueo temporal tras varios fallos.
    pub fn verificar_clave(&mut self, clave: &str, ahora: u64) -> Result<(), ErrorApi> {
        let Some(g) = &self.clave else {
            return error(Codigo::SinReclamar, "el dispositivo todavía no tiene clave");
        };
        if ahora < self.bloqueado_hasta_ms {
            return error(Codigo::Bloqueado, "demasiados intentos; espera un minuto");
        }
        let h = hash(&[&g.sal, clave]);
        if iguales(&h, &g.hash) {
            self.fallos = 0;
            return Ok(());
        }
        // Un programa con una clave vieja la repite sin parar: cuenta como un solo intento,
        // para que no deje bloqueado el dispositivo a los demás.
        if self.ultima_erronea != h {
            self.ultima_erronea = h;
            self.fallos += 1;
        }
        if self.fallos >= MAX_FALLOS {
            self.fallos = 0;
            self.bloqueado_hasta_ms = ahora + BLOQUEO_MS;
        }
        error(
            Codigo::ClaveIncorrecta,
            "la clave del dispositivo no es correcta",
        )
    }

    /// Define la clave (dispositivo sin reclamar) o la cambia (exige la actual).
    pub fn cambiar_clave(
        &mut self,
        actual: Option<&str>,
        nueva: &str,
        ahora: u64,
    ) -> Result<(), ErrorApi> {
        match actual {
            Some(a) if self.reclamado() => self.verificar_clave(a, ahora)?,
            None if self.reclamado() => {
                return error(Codigo::YaReclamado, "el dispositivo ya tiene clave");
            }
            _ => {}
        }
        let largo = nueva.chars().count();
        if !(MIN_CLAVE..=MAX_CLAVE).contains(&largo) {
            return error(
                Codigo::Invalido,
                format!("la clave debe tener entre {MIN_CLAVE} y {MAX_CLAVE} caracteres"),
            );
        }
        self.clave = Some(ClaveGuardada {
            hash: hash(&[&self.sal_nueva, nueva]),
            sal: self.sal_nueva.clone(),
        });
        self.version_datos += 1;
        Ok(())
    }

    /// Recuperación con acceso físico (consola serial): el dispositivo queda sin reclamar.
    pub fn olvidar_clave(&mut self) {
        self.clave = None;
        self.version_datos += 1;
    }

    // ----- Usuarios -------------------------------------------------------------------------

    pub fn registrar(&mut self, r: &Registro, ahora: u64) -> Result<Salida, ErrorApi> {
        if r.protocolo != VERSION {
            return error(Codigo::ProtocoloIncompatible, mensaje_version(r.protocolo));
        }
        if !es_uuid(&r.id) || !es_token(&r.token) {
            return error(
                Codigo::Invalido,
                "identificador o token con formato inválido",
            );
        }
        let nombre = validar_nombre(&r.nombre)?;
        if self.reclamado() {
            self.verificar_clave(&r.clave, ahora)?;
        } else {
            self.cambiar_clave(None, &r.clave, ahora)?;
        }

        let token_hash = hash(&[&r.token]);
        if let Some(i) = self.cuentas.iter().position(|c| c.id == r.id) {
            // Repetición del mismo registro. Con otro token sería una suplantación: conocer la
            // clave del dispositivo no da derecho a quedarse con la identidad de alguien más.
            if !iguales(&self.cuentas[i].token_hash, &token_hash) {
                return error(
                    Codigo::IdEnUso,
                    "ese identificador pertenece a otro registro",
                );
            }
            return Ok(self.actualizar_perfil(i, Some(nombre), Some(r.color)));
        }
        let libre = (0..MAX_USUARIOS as u8).find(|r| self.cuentas.iter().all(|c| c.ranura != *r));
        let Some(ranura) = libre else {
            return error(
                Codigo::RegistroLleno,
                format!(
                    "ya hay {MAX_USUARIOS} usuarios; elimina alguno desde la página del dispositivo"
                ),
            );
        };
        self.cuentas.push(Cuenta {
            ranura,
            id: r.id.clone(),
            nombre,
            color: r.color,
            token_hash,
            estado: EstadoUsuario::Desconectado,
            visto_ms: None,
            canal: None,
        });
        self.version_datos += 1;
        let usuario = self.ver(self.cuentas.len() - 1);
        let mut s = Salida::default();
        self.publicar(
            Cambio {
                usuario: Some(usuario),
                ..Default::default()
            },
            &mut s,
        );
        Ok(s)
    }

    pub fn eliminar(&mut self, id: &str) -> Result<Salida, ErrorApi> {
        let Some(i) = self.cuentas.iter().position(|c| c.id == id) else {
            return error(Codigo::NoExiste, "no existe ese usuario");
        };
        let c = self.cuentas.remove(i);
        self.version_datos += 1;
        let mut s = Salida::default();
        if let Some(canal) = c.canal {
            let e = ErrorApi::new(
                Codigo::NoAutorizado,
                "este usuario fue eliminado del dispositivo",
            );
            self.expulsar(canal, e, &mut s);
        }
        self.publicar(
            Cambio {
                eliminado: Some(c.id),
                ..Default::default()
            },
            &mut s,
        );
        Ok(s)
    }

    /// ¿Son válidas estas credenciales de usuario? (para las consultas por HTTP)
    pub fn autenticar(&self, id: &str, token: &str) -> bool {
        self.buscar_con_token(id, token).is_some()
    }

    fn buscar_con_token(&self, id: &str, token: &str) -> Option<usize> {
        let h = hash(&[token]);
        self.cuentas
            .iter()
            .position(|c| c.id == id && iguales(&c.token_hash, &h))
    }

    // ----- Configuración del dispositivo ----------------------------------------------------

    pub fn fijar_brillo(&mut self, brillo: u8) {
        if self.brillo != brillo {
            self.brillo = brillo;
            self.version_datos += 1;
        }
    }

    /// Modo manual (diagnóstico) durante `minutos`; 0 vuelve al modo automático. Siempre
    /// caduca solo, para que la luz no quede mintiendo si alguien lo olvida encendido.
    pub fn fijar_manual(&mut self, minutos: u32, ahora: u64) -> Result<Salida, ErrorApi> {
        if minutos > MAX_MANUAL_MIN {
            return error(
                Codigo::Invalido,
                format!("minutos debe estar entre 0 y {MAX_MANUAL_MIN}"),
            );
        }
        self.manual_hasta_ms = (minutos > 0).then(|| ahora + u64::from(minutos) * 60_000);
        let mut s = Salida::default();
        self.publicar(Cambio::default(), &mut s);
        Ok(s)
    }

    pub fn instantanea(&self, ahora: u64) -> Instantanea {
        let usuarios = (0..self.cuentas.len())
            .map(|i| Usuario {
                visto_hace_s: self.cuentas[i]
                    .visto_ms
                    .map(|v| ahora.saturating_sub(v) / 1000),
                ..self.ver(i)
            })
            .collect();
        Instantanea {
            protocolo: VERSION,
            arranque: self.arranque,
            rev: self.rev,
            usuarios,
            global: self.global,
            general: self.general,
        }
    }

    // ----- Conexiones -----------------------------------------------------------------------

    /// Se abrió un canal. El límite de clientes se aplica al identificarse: así quien
    /// reconecta puede ocupar el lugar de su propia sesión anterior.
    pub fn abrir(&mut self, canal: Canal, ahora: u64) -> Salida {
        let mut s = Salida::default();
        if self.conexiones.iter().any(|c| c.canal == canal) {
            return s;
        }
        let sin_identificar = self
            .conexiones
            .iter()
            .filter(|c| c.usuario.is_none())
            .count();
        if sin_identificar >= MAX_SIN_IDENTIFICAR {
            s.a(
                canal,
                &DeServidor::Error {
                    n: None,
                    error: lleno(),
                },
            );
            s.cerrar.push(canal);
            return s;
        }
        self.conexiones.push(Conexion {
            canal,
            usuario: None,
            abierta_ms: ahora,
            fichas: RAFAGA,
            repuesta_ms: ahora,
        });
        s
    }

    /// El canal se cerró sin `adios`. El usuario conserva su estado hasta que expire, para que
    /// una reconexión rápida no haga parpadear la luz.
    pub fn cerrado(&mut self, canal: Canal) {
        self.conexiones.retain(|c| c.canal != canal);
        for c in &mut self.cuentas {
            if c.canal == Some(canal) {
                c.canal = None;
            }
        }
    }

    /// Procesa un mensaje de texto de un canal abierto.
    pub fn recibir(&mut self, canal: Canal, texto: &str, ahora: u64) -> Salida {
        let mut s = Salida::default();
        let Some(i) = self.conexiones.iter().position(|c| c.canal == canal) else {
            s.cerrar.push(canal);
            return s;
        };
        if !self.conexiones[i].gastar_ficha(ahora) {
            let e = ErrorApi::new(
                Codigo::DemasiadasSolicitudes,
                "demasiados mensajes seguidos",
            );
            self.expulsar(canal, e, &mut s);
            return s;
        }
        let mensaje = if texto.len() > MAX_MENSAJE {
            Err("el mensaje es demasiado largo".to_owned())
        } else {
            serde_json::from_str::<DeCliente>(texto).map_err(|e| format!("mensaje inválido: {e}"))
        };
        let mensaje = match mensaje {
            Ok(m) => m,
            Err(texto) => {
                self.expulsar(canal, ErrorApi::new(Codigo::Invalido, texto), &mut s);
                return s;
            }
        };

        let cuenta = self.conexiones[i]
            .usuario
            .as_ref()
            .and_then(|id| self.cuentas.iter().position(|c| c.id == *id));
        match (mensaje, cuenta) {
            (
                DeCliente::Hola {
                    protocolo,
                    id,
                    token,
                    estado,
                },
                None,
            ) => {
                self.saludar(i, protocolo, &id, &token, estado, ahora, &mut s);
            }
            (DeCliente::Hola { .. }, Some(_)) | (_, None) => {
                let e = ErrorApi::new(
                    Codigo::NoAutorizado,
                    "el primer mensaje, y solo el primero, debe ser hola",
                );
                self.expulsar(canal, e, &mut s);
            }
            (DeCliente::Estado { estado }, Some(u)) => {
                self.cuentas[u].visto_ms = Some(ahora);
                self.fijar_estado(u, estado.into(), &mut s);
                s.a(canal, &DeServidor::Latido { rev: self.rev });
            }
            (DeCliente::Perfil { n, nombre, color }, Some(u)) => {
                self.cuentas[u].visto_ms = Some(ahora);
                let r = nombre.map(|n| validar_nombre(&n)).transpose();
                match r {
                    Ok(nombre) => {
                        let mut parcial = self.actualizar_perfil(u, nombre, color);
                        s.envios.append(&mut parcial.envios);
                        s.a(canal, &DeServidor::Ok { n });
                    }
                    Err(error) => s.a(canal, &DeServidor::Error { n: Some(n), error }),
                }
            }
            (
                DeCliente::Global {
                    n,
                    version,
                    libre,
                    multiple,
                },
                Some(u),
            ) => {
                self.cuentas[u].visto_ms = Some(ahora);
                let nuevo = Global {
                    libre: libre.unwrap_or(self.global.libre),
                    multiple: multiple.unwrap_or(self.global.multiple),
                    version: self.global.version,
                };
                if nuevo == self.global {
                    s.a(canal, &DeServidor::Ok { n }); // ya está así: repetir no hace daño
                } else if version != self.global.version {
                    let error = ErrorApi::new(
                        Codigo::Conflicto,
                        "otra persona cambió los colores globales al mismo tiempo",
                    );
                    s.a(canal, &DeServidor::Error { n: Some(n), error });
                } else {
                    self.global = Global {
                        version: version.wrapping_add(1),
                        ..nuevo
                    };
                    self.version_datos += 1;
                    self.publicar(
                        Cambio {
                            global: Some(self.global),
                            ..Default::default()
                        },
                        &mut s,
                    );
                    s.a(canal, &DeServidor::Ok { n });
                }
            }
            (DeCliente::Sincronizar, Some(u)) => {
                self.cuentas[u].visto_ms = Some(ahora);
                s.a(canal, &DeServidor::Instantanea(self.instantanea(ahora)));
            }
            (DeCliente::Adios, Some(u)) => {
                self.cuentas[u].canal = None;
                self.conexiones.remove(i);
                self.fijar_estado(u, EstadoUsuario::Desconectado, &mut s);
                s.cerrar.push(canal);
            }
        }
        s
    }

    /// Llamar cada segundo: vence sesiones, conexiones sin autenticar y el modo manual.
    pub fn tic(&mut self, ahora: u64) -> Salida {
        let mut s = Salida::default();
        for u in 0..self.cuentas.len() {
            let c = &self.cuentas[u];
            let vencida = c
                .visto_ms
                .is_none_or(|v| ahora.saturating_sub(v) >= u64::from(EXPIRA_S) * 1000);
            if c.estado != EstadoUsuario::Desconectado && vencida {
                if let Some(canal) = self.cuentas[u].canal.take() {
                    self.conexiones.retain(|c| c.canal != canal);
                    s.cerrar.push(canal);
                }
                self.fijar_estado(u, EstadoUsuario::Desconectado, &mut s);
            }
        }
        self.conexiones.retain(|c| {
            let vencida =
                c.usuario.is_none() && ahora.saturating_sub(c.abierta_ms) >= LIMITE_HOLA_MS;
            if vencida {
                s.cerrar.push(c.canal);
            }
            !vencida
        });
        if self.manual_hasta_ms.is_some_and(|fin| ahora >= fin) {
            self.manual_hasta_ms = None;
            self.publicar(Cambio::default(), &mut s);
        }
        s
    }

    // ----- Interno --------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn saludar(
        &mut self,
        conexion: usize,
        protocolo: u32,
        id: &str,
        token: &str,
        estado: Disponibilidad,
        ahora: u64,
        s: &mut Salida,
    ) {
        let canal = self.conexiones[conexion].canal;
        if protocolo != VERSION {
            let e = ErrorApi::new(Codigo::ProtocoloIncompatible, mensaje_version(protocolo));
            return self.expulsar(canal, e, s);
        }
        let Some(u) = self.buscar_con_token(id, token) else {
            let e = ErrorApi::new(
                Codigo::NoAutorizado,
                "este equipo no está registrado en el dispositivo",
            );
            return self.expulsar(canal, e, s);
        };
        let activas = self
            .conexiones
            .iter()
            .filter(|c| c.usuario.is_some())
            .count();
        if activas >= MAX_CONEXIONES && self.cuentas[u].canal.is_none() {
            return self.expulsar(canal, lleno(), s);
        }
        self.conexiones[conexion].usuario = Some(id.to_owned());
        // Una sola sesión por usuario: gana la más reciente.
        if let Some(anterior) = self.cuentas[u].canal.take() {
            let e = ErrorApi::new(
                Codigo::SesionReemplazada,
                "se abrió otra sesión con esta identidad",
            );
            self.expulsar(anterior, e, s);
        }
        self.cuentas[u].canal = Some(canal);
        self.cuentas[u].visto_ms = Some(ahora);
        // Primero la instantánea; el cambio que provoca esta conexión llega como evento.
        s.a(canal, &DeServidor::Instantanea(self.instantanea(ahora)));
        self.fijar_estado(u, estado.into(), s);
    }

    fn expulsar(&mut self, canal: Canal, error: ErrorApi, s: &mut Salida) {
        s.a(canal, &DeServidor::Error { n: None, error });
        s.cerrar.push(canal);
        self.cerrado(canal);
    }

    fn ver(&self, i: usize) -> Usuario {
        let c = &self.cuentas[i];
        Usuario {
            id: c.id.clone(),
            nombre: c.nombre.clone(),
            color: c.color,
            estado: c.estado,
            visto_hace_s: None,
        }
    }

    fn fijar_estado(&mut self, i: usize, estado: EstadoUsuario, s: &mut Salida) {
        if self.cuentas[i].estado != estado {
            self.cuentas[i].estado = estado;
            let usuario = Some(self.ver(i));
            self.publicar(
                Cambio {
                    usuario,
                    ..Default::default()
                },
                s,
            );
        }
    }

    fn actualizar_perfil(
        &mut self,
        i: usize,
        nombre: Option<String>,
        color: Option<Color>,
    ) -> Salida {
        let mut s = Salida::default();
        let c = &mut self.cuentas[i];
        let nombre = nombre.unwrap_or_else(|| c.nombre.clone());
        let color = color.unwrap_or(c.color);
        if nombre != c.nombre || color != c.color {
            c.nombre = nombre;
            c.color = color;
            self.version_datos += 1;
            let usuario = Some(self.ver(i));
            self.publicar(
                Cambio {
                    usuario,
                    ..Default::default()
                },
                &mut s,
            );
        }
        s
    }

    fn calcular_general(&self) -> General {
        let (mut en_junta, mut desconocidos, mut libres, mut color) = (0u8, 0u8, 0u8, None);
        for c in &self.cuentas {
            match c.estado {
                EstadoUsuario::EnJunta => {
                    en_junta += 1;
                    color = Some(c.color);
                }
                EstadoUsuario::Desconocido => desconocidos += 1,
                EstadoUsuario::Libre => libres += 1,
                EstadoUsuario::Desconectado => {}
            }
        }
        let (estado, color) = match en_junta {
            0 if desconocidos > 0 => (EstadoGeneral::Desconocido, None),
            0 if libres > 0 => (EstadoGeneral::Libre, Some(self.global.libre)),
            0 => (EstadoGeneral::SinUsuarios, None),
            1 => (EstadoGeneral::Individual, color),
            _ => (EstadoGeneral::Multiple, Some(self.global.multiple)),
        };
        General {
            estado,
            en_junta,
            color,
            manual: self.manual_hasta_ms.is_some(),
        }
    }

    /// Recalcula el estado general y, si algo cambió, sube la revisión y avisa a todos.
    fn publicar(&mut self, mut cambio: Cambio, s: &mut Salida) {
        let general = self.calcular_general();
        if general != self.general {
            self.general = general;
            cambio.general = Some(general);
        }
        if cambio == Cambio::default() {
            return;
        }
        self.rev = self.rev.wrapping_add(1);
        cambio.rev = self.rev;
        let canales: Vec<Canal> = self.cuentas.iter().filter_map(|c| c.canal).collect();
        if !canales.is_empty() {
            s.envios.push(Envio {
                canales,
                texto: json(&DeServidor::Cambio(cambio)),
            });
        }
    }
}

impl Conexion {
    fn gastar_ficha(&mut self, ahora: u64) -> bool {
        let nuevas = ahora.saturating_sub(self.repuesta_ms) / REPOSICION_MS;
        self.repuesta_ms += nuevas * REPOSICION_MS;
        self.fichas = (u64::from(self.fichas) + nuevas).min(u64::from(RAFAGA)) as u32;
        if self.fichas == 0 {
            return false;
        }
        self.fichas -= 1;
        true
    }
}

fn lleno() -> ErrorApi {
    ErrorApi::new(
        Codigo::DemasiadasConexiones,
        format!("ya hay {MAX_CONEXIONES} equipos conectados"),
    )
}

fn mensaje_version(cliente: u32) -> String {
    format!(
        "el dispositivo usa el protocolo {VERSION} y la aplicación el {cliente}; actualiza el más antiguo"
    )
}
