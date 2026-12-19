//! Búsqueda del ESP32 por mDNS/DNS-SD.
//!
//! Se hace una consulta puntual desde un puerto efímero (RFC 6762 §6.7) y se espera la
//! respuesta directa: no se escucha en el puerto 5353 ni queda nada abierto al terminar.
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use luz_nucleo::protocolo::SERVICIO_MDNS;
use simple_dns::rdata::RData;
use simple_dns::{CLASS, Name, Packet, QCLASS, QTYPE, Question, TYPE};

use crate::ajustes::Dispositivo;

const GRUPO: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);

fn consulta() -> io::Result<Vec<u8>> {
    let nombre = format!("{SERVICIO_MDNS}.local");
    let mut p = Packet::new_query(0x4c5a);
    p.questions.push(Question::new(
        Name::new_unchecked(&nombre),
        QTYPE::TYPE(TYPE::PTR),
        QCLASS::CLASS(CLASS::IN),
        true, // respuesta directa
    ));
    p.build_bytes_vec()
        .map_err(|e| io::Error::other(e.to_string()))
}

/// Extrae los dispositivos de una respuesta. `origen` es la IP que respondió: se usa esa y no
/// la del registro A, porque es la que seguro es alcanzable desde aquí.
pub fn interpretar(datos: &[u8], origen: IpAddr) -> Vec<Dispositivo> {
    let Ok(p) = Packet::parse(datos) else {
        return Vec::new();
    };
    let registros = || p.answers.iter().chain(&p.additional_records);
    let sufijo = format!(".{SERVICIO_MDNS}.local");
    registros()
        .filter_map(|r| {
            let RData::SRV(srv) = &r.rdata else {
                return None;
            };
            let nombre = r.name.to_string();
            // DNS no distingue mayúsculas, pero el nombre de la instancia sí se conserva.
            let instancia = nombre
                .len()
                .checked_sub(sufijo.len())
                .filter(|&i| {
                    nombre.is_char_boundary(i) && nombre[i..].eq_ignore_ascii_case(&sufijo)
                })
                .map(|i| nombre[..i].to_owned())?;
            let id = registros()
                .filter(|t| t.name == r.name)
                .find_map(|t| match &t.rdata {
                    RData::TXT(txt) => txt.attributes().get("id").cloned().flatten(),
                    _ => None,
                })
                .unwrap_or(instancia);
            let direccion = if srv.port == 80 {
                origen.to_string()
            } else {
                format!("{origen}:{}", srv.port)
            };
            Some(Dispositivo { id, direccion })
        })
        .collect()
}

/// Busca dispositivos en todas las interfaces IPv4 durante `espera`. Bloquea.
pub fn buscar(espera: Duration) -> io::Result<Vec<Dispositivo>> {
    let paquete = consulta()?;
    let mut sockets = Vec::new();
    for i in if_addrs::get_if_addrs()? {
        let IpAddr::V4(ip) = i.ip() else { continue };
        if i.is_loopback() {
            continue;
        }
        // Una interfaz caída o una VPN que no admite multidifusión no impide usar las demás.
        let abierto = UdpSocket::bind((ip, 0)).and_then(|s| {
            s.send_to(&paquete, GRUPO)?;
            s.set_read_timeout(Some(Duration::from_millis(100)))?;
            Ok(s)
        });
        match abierto {
            Ok(s) => sockets.push(s),
            Err(e) => tracing::debug!(interfaz = %i.name, error = %e, "sin mDNS en esta interfaz"),
        }
    }
    let mut hallados: Vec<Dispositivo> = Vec::new();
    let inicio = Instant::now();
    let mut repetida = false;
    let mut buf = [0u8; 2048];
    while !sockets.is_empty() && inicio.elapsed() < espera {
        if !repetida && inicio.elapsed() > espera / 2 {
            repetida = true; // UDP puede perderse: una segunda consulta basta
            for s in &sockets {
                let _ = s.send_to(&paquete, GRUPO);
            }
        }
        for s in &sockets {
            if let Ok((n, origen)) = s.recv_from(&mut buf) {
                for d in interpretar(&buf[..n], origen.ip()) {
                    if !hallados.iter().any(|h| h.id == d.id) {
                        hallados.push(d);
                    }
                }
            }
        }
    }
    hallados.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(hallados)
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_dns::ResourceRecord;
    use simple_dns::rdata::{SRV, TXT};

    fn respuesta(instancia: &str, puerto: u16, id: Option<&str>) -> Vec<u8> {
        let nombre = format!("{instancia}.{SERVICIO_MDNS}.local");
        let n = Name::new_unchecked(&nombre);
        let mut p = Packet::new_reply(1);
        let srv = SRV {
            priority: 0,
            weight: 0,
            port: puerto,
            target: Name::new_unchecked("luz.local"),
        };
        p.answers.push(ResourceRecord::new(
            n.clone(),
            CLASS::IN,
            120,
            RData::SRV(srv),
        ));
        let texto = id.map(|i| format!("id={i}"));
        if let Some(t) = &texto {
            let txt = TXT::new().with_string(t).unwrap();
            p.additional_records
                .push(ResourceRecord::new(n, CLASS::IN, 120, RData::TXT(txt)));
        }
        p.build_bytes_vec().unwrap()
    }

    #[test]
    fn interpreta_respuestas_y_tolera_basura() {
        let ip: IpAddr = "192.168.1.40".parse().unwrap();
        let d = |id: &str, dir: &str| {
            vec![Dispositivo {
                id: id.into(),
                direccion: dir.into(),
            }]
        };
        assert_eq!(
            interpretar(&respuesta("Luz-3F2A", 80, Some("Luz-3F2A")), ip),
            d("Luz-3F2A", "192.168.1.40")
        );
        assert_eq!(
            interpretar(&respuesta("Luz-3F2A", 8080, None), ip),
            d("Luz-3F2A", "192.168.1.40:8080")
        );
        assert!(interpretar(b"basura", ip).is_empty());
        let buena = respuesta("Luz-3F2A", 80, Some("x"));
        for n in 0..buena.len() {
            interpretar(&buena[..n], ip); // truncada en cualquier punto: no entra en pánico
        }
    }
}
