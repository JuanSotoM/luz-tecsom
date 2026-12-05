//! Tipos compartidos entre módulos. CONTRATO: no cambiar sin coordinar (ver docs/TAREA.md §3).
//! Sin dependencias de ESP-IDF: se compila también en el host (host-tests/).
use serde::{Deserialize, Serialize};

pub const LEDS_POR_TIRA: usize = 30;
pub const NUM_TIRAS: usize = 2;
/// Nivel máximo por canal para colores (igual que la app original).
pub const NIVEL_MAX_COLOR: u8 = 0xD5;
/// Nivel máximo por canal para blanco (igual que la app original).
pub const NIVEL_MAX_BLANCO: u8 = 0xA7;

/// Color en orden r, g, b. El reordenamiento a GRB lo hace `codificacion`.
pub type Rgb = [u8; 3];
/// Un cuadro completo: píxeles de cada tira.
pub type Cuadro = [[Rgb; LEDS_POR_TIRA]; NUM_TIRAS];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Efecto {
    Solido,
    Arcoiris,
    Marquee,
    ColorWater,
    Sirena,
    Ciclo,
    Respirar,
    Autoplay,
    ColorEnergy,
    ColorGradual,
}

impl Efecto {
    pub const TODOS: [Efecto; 10] = [
        Efecto::Solido,
        Efecto::Arcoiris,
        Efecto::Marquee,
        Efecto::ColorWater,
        Efecto::Sirena,
        Efecto::Ciclo,
        Efecto::Respirar,
        Efecto::Autoplay,
        Efecto::ColorEnergy,
        Efecto::ColorGradual,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EstadoTira {
    pub efecto: Efecto,
    pub color: Rgb,
    /// 0-100; 50 = velocidad nominal medida en la app original.
    pub velocidad: u8,
}

impl Default for EstadoTira {
    fn default() -> Self {
        Self { efecto: Efecto::Solido, color: [255, 255, 255], velocidad: 50 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estado {
    pub encendido: bool,
    /// Brillo global 0-255.
    pub brillo: u8,
    pub tiras: [EstadoTira; NUM_TIRAS],
}

impl Default for Estado {
    fn default() -> Self {
        Self { encendido: true, brillo: 128, tiras: [EstadoTira::default(), EstadoTira::default()] }
    }
}

pub type EstadoCompartido = std::sync::Arc<std::sync::Mutex<Estado>>;
