//! Contrato de comunicación, versión [`VERSION`]. Descripción completa en `docs/protocolo.md`.
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// Versión del protocolo. Sube solo con cambios incompatibles.
pub const VERSION: u32 = 1;
/// Servicio DNS-SD que anuncia el dispositivo.
pub const SERVICIO_MDNS: &str = "_luzly._tcp";
pub const RUTA_WS: &str = "/api/v1/ws";
pub const RUTA_INFO: &str = "/api/v1/info";
pub const RUTA_USUARIOS: &str = "/api/v1/usuarios";
pub const RUTA_INSTANTANEA: &str = "/api/v1/instantanea";
pub const RUTA_CLAVE: &str = "/api/v1/clave";
pub const RUTA_MANUAL: &str = "/api/v1/manual";

/// Cada cuánto reporta su estado un cliente aunque nada cambie.
pub const LATIDO_S: u32 = 10;
/// Sin comunicación durante este tiempo, el usuario pasa a desconectado.
pub const EXPIRA_S: u32 = 30;

pub const MAX_USUARIOS: usize = 16;
/// Clientes conectados a la vez (conexiones WebSocket).
pub const MAX_CONEXIONES: usize = 10;
/// Tamaño máximo de un mensaje del cliente, en bytes.
pub const MAX_MENSAJE: usize = 512;
/// Longitud máxima de un nombre, en caracteres.
pub const MAX_NOMBRE: usize = 24;
pub const MIN_CLAVE: usize = 8;
pub const MAX_CLAVE: usize = 64;
/// El token es de 128 bits: 32 dígitos hexadecimales en minúscula.
pub const LARGO_TOKEN: usize = 32;

/// Color RGB. En JSON viaja como `"#RRGGBB"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub [u8; 3]);

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02X}{g:02X}{b:02X}")
    }
}

impl FromStr for Color {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        const ERROR: &str = "el color debe tener la forma #RRGGBB";
        let hex = s.strip_prefix('#').ok_or(ERROR)?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ERROR);
        }
        let n = u32::from_str_radix(hex, 16).map_err(|_| ERROR)?;
        Ok(Color([(n >> 16) as u8, (n >> 8) as u8, n as u8]))
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(de::Error::custom)
    }
}

/// Lo que un cliente puede decir de sí mismo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disponibilidad {
    Libre,
    EnJunta,
    /// No se puede determinar de forma confiable. Nunca equivale a libre.
    Desconocido,
}

/// Estado de un usuario visto por el servidor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoUsuario {
    Libre,
    EnJunta,
    Desconocido,
    Desconectado,
}

impl From<Disponibilidad> for EstadoUsuario {
    fn from(d: Disponibilidad) -> Self {
        match d {
            Disponibilidad::Libre => Self::Libre,
            Disponibilidad::EnJunta => Self::EnJunta,
            Disponibilidad::Desconocido => Self::Desconocido,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usuario {
    pub id: String,
    pub nombre: String,
    pub color: Color,
    pub estado: EstadoUsuario,
    /// Segundos desde la última comunicación. Solo en las instantáneas; `None` si no se ha
    /// conectado desde que arrancó el dispositivo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visto_hace_s: Option<u64>,
}

/// Colores compartidos por todos. `version` aumenta con cada cambio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Global {
    pub libre: Color,
    pub multiple: Color,
    pub version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoGeneral {
    /// No hay nadie conectado: no se sabe nada.
    SinUsuarios,
    /// Nadie consta en junta, pero alguien conectado no puede determinar su estado.
    Desconocido,
    Libre,
    /// Exactamente una persona en junta.
    Individual,
    /// Dos o más personas en junta.
    Multiple,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct General {
    pub estado: EstadoGeneral,
    pub en_junta: u8,
    /// Color calculado para la luz; `None` cuando no hay disponibilidad que mostrar.
    pub color: Option<Color>,
    /// La luz física está en modo manual (diagnóstico) y no muestra `color`.
    pub manual: bool,
}

/// Del cliente al servidor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum DeCliente {
    /// Primer mensaje obligatorio de cada conexión.
    Hola {
        protocolo: u32,
        id: String,
        token: String,
        estado: Disponibilidad,
    },
    /// Estado actual. Se envía al cambiar y cada [`LATIDO_S`] segundos (es el heartbeat).
    Estado { estado: Disponibilidad },
    /// Cambia el nombre o el color propios.
    Perfil {
        n: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nombre: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
    },
    /// Cambia colores globales. `version` es la que el cliente tenía a la vista.
    Global {
        n: u32,
        version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        libre: Option<Color>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        multiple: Option<Color>,
    },
    /// Pide una instantánea nueva (se detectó un hueco de revisiones).
    Sincronizar,
    /// Cierre ordenado: el usuario queda desconectado de inmediato.
    Adios,
}

/// Estado completo. Es lo primero que recibe un cliente autenticado.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instantanea {
    pub protocolo: u32,
    /// Identificador aleatorio de este arranque: si cambia, el dispositivo se reinició.
    pub arranque: u32,
    pub rev: u32,
    pub usuarios: Vec<Usuario>,
    pub global: Global,
    pub general: General,
}

/// Diferencia entre la revisión `rev - 1` y `rev`. Solo trae lo que cambió.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cambio {
    pub rev: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usuario: Option<Usuario>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eliminado: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global: Option<Global>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub general: Option<General>,
}

/// Del servidor al cliente.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum DeServidor {
    Instantanea(Instantanea),
    Cambio(Cambio),
    /// Respuesta a cada `estado`; `rev` permite notar eventos perdidos sin que haya cambios.
    Latido {
        rev: u32,
    },
    Ok {
        n: u32,
    },
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        n: Option<u32>,
        #[serde(flatten)]
        error: ErrorApi,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Codigo {
    Invalido,
    ProtocoloIncompatible,
    NoAutorizado,
    ClaveIncorrecta,
    SinReclamar,
    YaReclamado,
    Bloqueado,
    IdEnUso,
    RegistroLleno,
    NoExiste,
    Conflicto,
    DemasiadasSolicitudes,
    DemasiadasConexiones,
    SesionReemplazada,
    ModoAutomatico,
    Interno,
    /// Código de una versión más nueva del servidor.
    #[serde(other)]
    Otro,
}

impl Codigo {
    pub fn http(self) -> u16 {
        match self {
            Self::Invalido => 400,
            Self::ProtocoloIncompatible => 426,
            Self::NoAutorizado | Self::ClaveIncorrecta => 401,
            Self::SinReclamar => 403,
            Self::NoExiste => 404,
            Self::Conflicto
            | Self::IdEnUso
            | Self::YaReclamado
            | Self::SesionReemplazada
            | Self::ModoAutomatico => 409,
            Self::Bloqueado | Self::DemasiadasSolicitudes => 429,
            Self::RegistroLleno | Self::DemasiadasConexiones => 503,
            Self::Interno | Self::Otro => 500,
        }
    }
}

/// Error de la API: igual por HTTP y por WebSocket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorApi {
    pub codigo: Codigo,
    /// Texto para personas, en español.
    pub error: String,
}

impl ErrorApi {
    pub fn new(codigo: Codigo, error: impl Into<String>) -> Self {
        Self {
            codigo,
            error: error.into(),
        }
    }
}

impl fmt::Display for ErrorApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.error)
    }
}

impl std::error::Error for ErrorApi {}

/// Cuerpo de `POST /api/v1/usuarios`. El cliente genera `id` y `token`, así que repetir la
/// solicitud es inofensivo aunque se pierda la respuesta.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registro {
    pub protocolo: u32,
    pub id: String,
    pub token: String,
    pub nombre: String,
    pub color: Color,
    /// Clave del dispositivo. Si nadie lo ha reclamado, esta pasa a ser su clave.
    pub clave: String,
}

/// Respuesta pública de `GET /api/v1/info`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    pub producto: String,
    /// Identificador estable del dispositivo (derivado de su MAC).
    pub id: String,
    pub protocolo: u32,
    pub firmware: String,
    /// `false`: aún no tiene clave; la define quien se registre primero.
    pub reclamado: bool,
    pub usuarios: u8,
    pub conexiones: u8,
    pub max_usuarios: u8,
    pub max_conexiones: u8,
    pub uptime_s: u64,
    pub memoria_libre: u32,
    /// Mínimo histórico de memoria libre desde el arranque.
    pub memoria_minima: u32,
}

pub const PRODUCTO: &str = "luzly";

/// Recorta espacios y valida un nombre de usuario.
pub fn validar_nombre(nombre: &str) -> Result<String, ErrorApi> {
    let n = nombre.trim();
    if n.is_empty() || n.chars().count() > MAX_NOMBRE || n.chars().any(char::is_control) {
        return Err(ErrorApi::new(
            Codigo::Invalido,
            format!("el nombre debe tener entre 1 y {MAX_NOMBRE} caracteres"),
        ));
    }
    Ok(n.to_owned())
}

/// UUID en su forma canónica en minúsculas (8-4-4-4-12).
pub fn es_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

pub fn es_token(s: &str) -> bool {
    s.len() == LARGO_TOKEN && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_ida_y_vuelta_y_rechazos() {
        assert_eq!("#0a1BfF".parse(), Ok(Color([10, 27, 255])));
        assert_eq!(
            serde_json::to_string(&Color([10, 27, 255])).unwrap(),
            "\"#0A1BFF\""
        );
        for malo in [
            "", "#", "0A1BFF", "#0A1BF", "#0A1BFFF", "#GG0000", "#+12345", "#ñ1234",
        ] {
            assert!(malo.parse::<Color>().is_err(), "{malo}");
        }
    }

    #[test]
    fn formato_de_los_mensajes() {
        let m = DeCliente::Estado {
            estado: Disponibilidad::EnJunta,
        };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"t":"estado","estado":"en_junta"}"#
        );
        let e = DeServidor::Error {
            n: Some(3),
            error: ErrorApi::new(Codigo::Conflicto, "x"),
        };
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(
            json,
            r#"{"t":"error","n":3,"codigo":"conflicto","error":"x"}"#
        );
        assert_eq!(serde_json::from_str::<DeServidor>(&json).unwrap(), e);
        let c = DeServidor::Cambio(Cambio {
            rev: 9,
            eliminado: Some("a".into()),
            ..Default::default()
        });
        assert_eq!(
            serde_json::to_string(&c).unwrap(),
            r#"{"t":"cambio","rev":9,"eliminado":"a"}"#
        );
    }

    #[test]
    fn codigo_desconocido_no_rompe_al_cliente() {
        let e: ErrorApi = serde_json::from_str(r#"{"codigo":"algo_nuevo","error":"x"}"#).unwrap();
        assert_eq!(e.codigo, Codigo::Otro);
    }

    #[test]
    fn nombres_e_identificadores() {
        assert_eq!(validar_nombre("  Íñigo Ñ ").unwrap(), "Íñigo Ñ");
        assert!(validar_nombre(" ").is_err());
        assert!(validar_nombre("a\nb").is_err());
        assert!(validar_nombre(&"ñ".repeat(MAX_NOMBRE)).is_ok());
        assert!(validar_nombre(&"a".repeat(MAX_NOMBRE + 1)).is_err());
        assert!(es_uuid("123e4567-e89b-12d3-a456-426614174000"));
        assert!(!es_uuid("123E4567-e89b-12d3-a456-426614174000"));
        assert!(!es_uuid("123e4567e89b-12d3-a456-426614174000-"));
    }
}
