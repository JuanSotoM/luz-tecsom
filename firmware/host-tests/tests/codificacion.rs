//! Tests de host de la codificación WS2812 -> SPI 4:1 (docs/TAREA.md §4.1).
use luz_host_tests::codificacion::{BYTES_RESET, bytes_trama, codificar, codificar_byte};
use luz_host_tests::estado::{LEDS_POR_TIRA, Rgb};

fn trama(pixeles: &[Rgb]) -> Vec<u8> {
    // Relleno con basura para comprobar que se sobrescribe todo.
    let mut buf = vec![0x5A; bytes_trama(pixeles.len())];
    codificar(pixeles, &mut buf);
    buf
}

#[test]
fn negro_son_12_bytes_0x88() {
    let buf = trama(&[[0, 0, 0]]);
    assert_eq!(&buf[..12], &[0x88; 12]);
}

#[test]
fn rojo_puro_en_orden_grb() {
    let buf = trama(&[[255, 0, 0]]);
    assert_eq!(&buf[0..4], &[0x88; 4], "G = 0");
    assert_eq!(&buf[4..8], &[0xCC; 4], "R = 0xFF");
    assert_eq!(&buf[8..12], &[0x88; 4], "B = 0");
}

#[test]
fn verde_y_azul_puros() {
    let buf = trama(&[[0, 255, 0], [0, 0, 255]]);
    assert_eq!(&buf[0..4], &[0xCC; 4]);
    assert_eq!(&buf[4..12], &[0x88; 8]);
    assert_eq!(&buf[12..20], &[0x88; 8]);
    assert_eq!(&buf[20..24], &[0xCC; 4]);
}

#[test]
fn byte_0xa5_patron_msb_primero() {
    // 0xA5 = 1010_0101 -> (1,0)(1,0)(0,1)(0,1) -> C8 C8 8C 8C
    assert_eq!(codificar_byte(0xA5), [0xC8, 0xC8, 0x8C, 0x8C]);
    let buf = trama(&[[0xA5, 0, 0]]);
    assert_eq!(&buf[4..8], &[0xC8, 0xC8, 0x8C, 0x8C]);
}

#[test]
fn longitud_coincide_con_bytes_trama() {
    assert_eq!(bytes_trama(LEDS_POR_TIRA), LEDS_POR_TIRA * 12 + BYTES_RESET);
    assert_eq!(bytes_trama(30), 400);
    let pixeles = [[1, 2, 3]; LEDS_POR_TIRA];
    let buf = trama(&pixeles);
    assert_eq!(buf.len(), bytes_trama(LEDS_POR_TIRA));
}

#[test]
fn reset_queda_en_cero() {
    let pixeles = [[255, 255, 255]; LEDS_POR_TIRA];
    let buf = trama(&pixeles);
    let datos = LEDS_POR_TIRA * 12;
    assert!(buf[..datos].iter().all(|&b| b == 0xCC));
    assert_eq!(buf.len() - datos, BYTES_RESET);
    assert!(buf[datos..].iter().all(|&b| b == 0x00));
}

#[test]
fn cada_nibble_empieza_en_alto() {
    // Todo bit de LED arranca con un bit SPI en alto y termina en bajo.
    for v in 0..=255u8 {
        for b in codificar_byte(v) {
            for nib in [b >> 4, b & 0x0F] {
                assert!(nib == 0b1000 || nib == 0b1100, "valor {v:#04x} -> {b:#04x}");
            }
        }
    }
}

#[test]
#[should_panic]
fn buffer_corto_entra_en_panico() {
    let mut buf = [0u8; 12];
    codificar(&[[0, 0, 0]], &mut buf);
}
