//! Del estado general a las tiras: ninguna situación sin información parece disponibilidad.
use luz_host_tests::efectos::Motor;
use luz_host_tests::estado::Efecto;
use luz_host_tests::luz::automatica;
use luz_nucleo::protocolo::{Color, EstadoGeneral, General};

fn general(estado: EstadoGeneral, color: Option<[u8; 3]>) -> General {
    General { estado, en_junta: 0, color: color.map(Color), manual: false }
}

#[test]
fn colores_confirmados_van_fijos_en_las_dos_tiras() {
    for estado in [EstadoGeneral::Libre, EstadoGeneral::Individual, EstadoGeneral::Multiple] {
        let e = automatica(&general(estado, Some([1, 2, 3])), 200);
        assert!(e.encendido && e.brillo == 200 && e.tiras[0] == e.tiras[1]);
        assert_eq!((e.tiras[0].efecto, e.tiras[0].color), (Efecto::Solido, [1, 2, 3]));
    }
}

#[test]
fn desconocido_pulsa_y_sin_usuarios_se_apaga() {
    let e = automatica(&general(EstadoGeneral::Desconocido, None), 255);
    assert!(e.encendido && e.tiras.iter().all(|t| t.efecto == Efecto::Respirar));
    assert!(!automatica(&general(EstadoGeneral::SinUsuarios, None), 255).encendido);
}

#[test]
fn el_cambio_de_color_llega_al_siguiente_cuadro() {
    let mut m = Motor::new();
    let libre = automatica(&general(EstadoGeneral::Libre, Some([255, 255, 255])), 255);
    for t in 0..100 {
        m.cuadro(&libre, t * 20);
    }
    let junta = automatica(&general(EstadoGeneral::Individual, Some([0, 0, 255])), 255);
    assert!(m.cuadro(&junta, 2020).iter().flatten().all(|p| p[0] == 0 && p[1] == 0 && p[2] > 0));
}
