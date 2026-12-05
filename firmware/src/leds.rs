//! Salida física a las tiras: SPI + DMA. Ver docs/TAREA.md §4.1.
//!
//! Cada tira tiene su propio bus SPI con DMA y solo usa MOSI:
//! - tira 0: SPI2 (HSPI) -> MOSI GPIO32
//! - tira 1: SPI3 (VSPI) -> MOSI GPIO33
//!
//! No hace falta ningún pin físico para SCLK, MISO ni CS: el bus se crea con
//! `SpiDriver::new_without_sclk` (SCLK = -1), sin MISO y el dispositivo sin CS.
use esp_idf_svc::hal::gpio::{AnyIOPin, AnyOutputPin, Gpio32, Gpio33, OutputPin};
use esp_idf_svc::hal::spi::config::{BitOrder, Config, DriverConfig, MODE_0};
use esp_idf_svc::hal::spi::{Dma, SPI2, SPI3, SpiAnyPins, SpiDeviceDriver, SpiDriver};
use esp_idf_svc::hal::units::Hertz;

use crate::codificacion::{self, SPI_HZ, bytes_trama};
use crate::estado::{LEDS_POR_TIRA, NUM_TIRAS, Rgb};

pub trait SalidaLed {
    fn enviar(&mut self, tira: usize, pixeles: &[Rgb]) -> anyhow::Result<()>;
}

/// Bytes SPI de una trama completa (30 LEDs × 12 + 40 de reset = 400).
const TAM_TRAMA: usize = bytes_trama(LEDS_POR_TIRA);
/// `max_transfer_sz` del bus: la trama completa debe entrar en UNA transacción DMA
/// (esp-idf-hal parte las escrituras en trozos de este tamaño). Debe ser múltiplo de 4.
const TAM_DMA: usize = (TAM_TRAMA + 3) & !3;

const _: () = assert!(NUM_TIRAS == 2, "SalidaSpi usa un bus SPI por tira (SPI2 y SPI3)");
const _: () = assert!(TAM_DMA >= TAM_TRAMA && TAM_DMA % 4 == 0);
// Las tramas de cualquier largo n (12n + 40) son múltiplo de 4: el driver de ESP-IDF no
// necesita copiar a un buffer DMA temporal por desalineación del largo.
const _: () = assert!(TAM_TRAMA % 4 == 0);

/// Buffer de trama alineado a 4 bytes (requisito de DMA en el ESP32 para no copiar).
#[repr(C, align(4))]
struct BufferDma([u8; TAM_TRAMA]);

struct Tira {
    spi: SpiDeviceDriver<'static, SpiDriver<'static>>,
    /// En el heap (RAM interna, apta para DMA); se reserva una vez y se reutiliza.
    buf: Box<BufferDma>,
}

impl Tira {
    fn new<S: SpiAnyPins + 'static>(spi: S, mosi: impl OutputPin + 'static) -> anyhow::Result<Self> {
        let bus = SpiDriver::new_without_sclk(
            spi,
            mosi,
            None::<AnyIOPin<'static>>, // sin MISO
            &DriverConfig::new().dma(Dma::Auto(TAM_DMA)),
        )?;
        let config = Config::new()
            .baudrate(Hertz(SPI_HZ))
            .data_mode(MODE_0)
            .bit_order(BitOrder::MsbFirst)
            .write_only(true)
            // Con interrupciones: la tarea se bloquea (~1.4 ms por trama) en vez de girar
            // en espera activa; el DMA garantiza la temporización de los bits.
            .polling(false)
            .queue_size(1);
        let spi = SpiDeviceDriver::new(bus, None::<AnyOutputPin<'static>>, &config)?; // sin CS

        let buf = Box::new(BufferDma([0; TAM_TRAMA]));
        if !es_ram_dma(buf.0.as_ptr()) {
            log::warn!("leds: buffer SPI fuera de RAM interna DMA; ESP-IDF copiará en cada trama");
        }

        let mut tira = Self { spi, buf };
        // MOSI en reposo en bajo: el periférico SPI del ESP32 deja la línea con el último
        // bit enviado. Una trama inicial toda en 0x00 la deja en bajo (y sirve de reset);
        // después, cada trama termina con BYTES_RESET bytes 0x00, así que vuelve a bajo.
        tira.spi.write(&tira.buf.0)?;
        Ok(tira)
    }

    fn enviar(&mut self, pixeles: &[Rgb]) -> anyhow::Result<()> {
        let trama = &mut self.buf.0[..bytes_trama(pixeles.len())];
        codificacion::codificar(pixeles, trama);
        // Una sola transacción DMA: trama.len() <= TAM_DMA (= max_transfer_sz).
        self.spi.write(trama)?;
        Ok(())
    }
}

/// ¿Está `ptr` en la DRAM interna que alcanza el DMA del ESP32 (SOC_DMA_LOW..SOC_DMA_HIGH)?
fn es_ram_dma(ptr: *const u8) -> bool {
    (0x3FFA_E000..0x4000_0000).contains(&(ptr as usize))
}

/// Salida a las dos tiras WS2812 por SPI + DMA (codificación 4:1, ver `codificacion`).
pub struct SalidaSpi {
    tiras: [Tira; NUM_TIRAS],
}

impl SalidaSpi {
    /// Configura SPI2 -> GPIO32 (tira 0) y SPI3 -> GPIO33 (tira 1), ambos con DMA,
    /// modo 0, `SPI_HZ`, solo MOSI, y deja ambas líneas en bajo.
    pub fn new(
        spi2: SPI2<'static>,
        spi3: SPI3<'static>,
        gpio32: Gpio32<'static>,
        gpio33: Gpio33<'static>,
    ) -> anyhow::Result<Self> {
        let tira0 = Tira::new(spi2, gpio32)?;
        let tira1 = Tira::new(spi3, gpio33)?;
        log::info!(
            "leds: SPI2->GPIO32, SPI3->GPIO33, {} Hz, DMA, {} bytes por trama",
            SPI_HZ,
            TAM_TRAMA
        );
        Ok(Self { tiras: [tira0, tira1] })
    }
}

impl SalidaLed for SalidaSpi {
    /// Codifica `pixeles` (como mucho `LEDS_POR_TIRA`) y los escribe en la tira `tira`
    /// en una sola transacción. No asigna memoria (salvo en la ruta de error).
    fn enviar(&mut self, tira: usize, pixeles: &[Rgb]) -> anyhow::Result<()> {
        anyhow::ensure!(
            pixeles.len() <= LEDS_POR_TIRA,
            "demasiados píxeles: {} > {}",
            pixeles.len(),
            LEDS_POR_TIRA
        );
        let t = self
            .tiras
            .get_mut(tira)
            .ok_or_else(|| anyhow::anyhow!("tira {tira} fuera de rango (hay {NUM_TIRAS})"))?;
        t.enviar(pixeles)
    }
}
