//! Reusa los módulos puros del firmware para probarlos en el host: `cd host-tests && cargo test`.
#[path = "../../src/estado.rs"]
pub mod estado;
#[path = "../../src/efectos.rs"]
pub mod efectos;
#[path = "../../src/codificacion.rs"]
pub mod codificacion;
#[path = "../../src/luz.rs"]
pub mod luz;
