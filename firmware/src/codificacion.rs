//! Codificación WS2812 -> bytes SPI (4 bits SPI por bit de LED). Lógica pura.
//! Ver docs/TAREA.md §4.1.
use crate::estado::Rgb;

/// Frecuencia del reloj SPI: un bit SPI ≈ 0.44 us, bit de LED ≈ 1.76 us (≈568 kHz).
pub const SPI_HZ: u32 = 2_272_727;
/// Bytes de reset (línea en bajo) agregados al final de cada trama.
pub const BYTES_RESET: usize = 40;
/// Bytes SPI por byte de color (8 bits de LED × 4 bits SPI = 32 bits).
pub const BYTES_SPI_POR_BYTE: usize = 4;
/// Bytes SPI por LED (G, R, B).
pub const BYTES_SPI_POR_LED: usize = 3 * BYTES_SPI_POR_BYTE;

/// Patrón SPI (4 bits) de un bit de LED en 0: alto 1 bit SPI, bajo 3.
pub const PATRON_BIT0: u8 = 0b1000;
/// Patrón SPI (4 bits) de un bit de LED en 1: alto 2 bits SPI, bajo 2.
pub const PATRON_BIT1: u8 = 0b1100;

/// Bytes SPI necesarios para `n_leds`.
pub const fn bytes_trama(n_leds: usize) -> usize {
    n_leds * BYTES_SPI_POR_LED + BYTES_RESET
}

/// Patrón de 4 bits SPI para un bit de LED.
#[inline(always)]
const fn patron(bit: u8) -> u8 {
    if bit & 1 != 0 { PATRON_BIT1 } else { PATRON_BIT0 }
}

/// Codifica un byte de color en 4 bytes SPI, MSB primero.
/// Cada byte SPI lleva dos bits de LED: el más significativo en el nibble alto.
#[inline]
pub const fn codificar_byte(valor: u8) -> [u8; BYTES_SPI_POR_BYTE] {
    let mut out = [0u8; BYTES_SPI_POR_BYTE];
    let mut i = 0;
    while i < BYTES_SPI_POR_BYTE {
        let alto = 7 - 2 * i as u32; // bit 7, 5, 3, 1
        out[i] = (patron(valor >> alto) << 4) | patron(valor >> (alto - 1));
        i += 1;
    }
    out
}

/// Codifica `pixeles` (RGB) en `salida` (orden GRB, MSB primero, bit0=1000, bit1=1100) + reset.
/// `salida.len()` debe ser `bytes_trama(pixeles.len())`; si es más largo, todo lo que sigue a
/// los datos queda en 0x00 (reset más largo). No asigna memoria.
///
/// # Panics
/// Si `salida` es más corta que `bytes_trama(pixeles.len())`.
pub fn codificar(pixeles: &[Rgb], salida: &mut [u8]) {
    let datos = pixeles.len() * BYTES_SPI_POR_LED;
    assert!(
        salida.len() >= datos + BYTES_RESET,
        "buffer SPI demasiado corto: {} < {}",
        salida.len(),
        datos + BYTES_RESET
    );
    let (cuerpo, reset) = salida.split_at_mut(datos);
    for (&[r, g, b], led) in pixeles.iter().zip(cuerpo.chunks_exact_mut(BYTES_SPI_POR_LED)) {
        led[0..4].copy_from_slice(&codificar_byte(g));
        led[4..8].copy_from_slice(&codificar_byte(r));
        led[8..12].copy_from_slice(&codificar_byte(b));
    }
    reset.fill(0x00);
}
