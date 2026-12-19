//! Copia local de lo que publica el ESP32. Solo para mostrar: nunca decide nada.
use luz_nucleo::protocolo::{Cambio, Disponibilidad, EstadoGeneral, EstadoUsuario, Instantanea};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conexion {
    /// Falta el registro inicial.
    SinConfigurar,
    Conectando,
    Conectado,
    /// Sin comunicación; se sigue reintentando.
    SinConexion(String),
    /// Reintentar no basta: hace falta que la persona intervenga.
    Rechazado(String),
}

/// Todo lo que la interfaz necesita para pintarse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vista {
    pub conexion: Conexion,
    pub mi_id: String,
    pub propio: Disponibilidad,
    /// Último estado recibido. Solo es actual mientras `conexion` sea `Conectado`.
    pub datos: Option<Instantanea>,
}

impl Vista {
    /// Los datos, solo si están vigentes.
    pub fn vigente(&self) -> Option<&Instantanea> {
        self.datos
            .as_ref()
            .filter(|_| self.conexion == Conexion::Conectado)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Aplicado {
    Si,
    /// Evento repetido: se ignora.
    Repetido,
    /// Falta al menos un evento: hay que pedir una instantánea.
    Hueco,
}

/// Aplica un evento si es exactamente el siguiente.
pub fn aplicar(i: &mut Instantanea, c: Cambio) -> Aplicado {
    match c.rev.wrapping_sub(i.rev) {
        1 => {}
        d if d == 0 || d > u32::MAX / 2 => return Aplicado::Repetido,
        _ => return Aplicado::Hueco,
    }
    i.rev = c.rev;
    if let Some(u) = c.usuario {
        match i.usuarios.iter_mut().find(|x| x.id == u.id) {
            Some(x) => *x = u,
            None => i.usuarios.push(u),
        }
    }
    if let Some(id) = c.eliminado {
        i.usuarios.retain(|u| u.id != id);
    }
    if let Some(g) = c.global {
        i.global = g;
    }
    if let Some(g) = c.general {
        i.general = g;
    }
    Aplicado::Si
}

pub fn texto_usuario(e: EstadoUsuario) -> &'static str {
    match e {
        EstadoUsuario::Libre => "Libre",
        EstadoUsuario::EnJunta => "En junta",
        EstadoUsuario::Desconocido => "Desconocido",
        EstadoUsuario::Desconectado => "Desconectado",
    }
}

pub fn texto_general(i: &Instantanea) -> String {
    let g = i.general;
    match g.estado {
        EstadoGeneral::SinUsuarios => "sin información".into(),
        EstadoGeneral::Desconocido => "disponibilidad sin confirmar".into(),
        EstadoGeneral::Libre => "todos libres".into(),
        EstadoGeneral::Individual => "1 persona en junta".into(),
        EstadoGeneral::Multiple => format!("{} personas en junta", g.en_junta),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luz_nucleo::protocolo::{Color, General, Global, Usuario};

    fn base(rev: u32) -> Instantanea {
        Instantanea {
            protocolo: 1,
            arranque: 1,
            rev,
            usuarios: vec![],
            global: Global {
                libre: Color([255; 3]),
                multiple: Color([255, 0, 0]),
                version: 1,
            },
            general: General {
                estado: EstadoGeneral::SinUsuarios,
                en_junta: 0,
                color: None,
                manual: false,
            },
        }
    }

    #[test]
    fn eventos_en_orden_repetidos_y_perdidos() {
        let u = Usuario {
            id: "a".into(),
            nombre: "Ana".into(),
            color: Color([0, 0, 255]),
            estado: EstadoUsuario::Libre,
            visto_hace_s: None,
        };
        let evento = |rev| Cambio {
            rev,
            usuario: Some(u.clone()),
            ..Default::default()
        };
        let mut i = base(5);
        assert_eq!(aplicar(&mut i, evento(6)), Aplicado::Si);
        assert_eq!(aplicar(&mut i, evento(6)), Aplicado::Repetido);
        assert_eq!(aplicar(&mut i, evento(3)), Aplicado::Repetido);
        assert_eq!(aplicar(&mut i, evento(8)), Aplicado::Hueco);
        assert_eq!((i.rev, i.usuarios.len()), (6, 1));
        assert_eq!(
            aplicar(
                &mut i,
                Cambio {
                    rev: 7,
                    eliminado: Some("a".into()),
                    ..Default::default()
                }
            ),
            Aplicado::Si
        );
        assert!(i.usuarios.is_empty());
        let mut i = base(u32::MAX);
        assert_eq!(
            aplicar(&mut i, evento(0)),
            Aplicado::Si,
            "el contador puede dar la vuelta"
        );
    }
}
