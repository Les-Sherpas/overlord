//! Mimic, the one model gateway: its address and key ([`config`]) and the words for what goes wrong ([`error`]). Every
//! gateway route is under `mimic.url` and takes `Authorization: Bearer <key>`; omp reaches Mimic through the `models.yml`
//! overlordd generates, overlordd's own calls through the gateway client. Mimic's `/status` and `/requests` are read on
//! its control API when it runs on this host, else on the gateway ([`reads`]).

pub mod config;
pub mod control;
pub mod error;
pub mod gateway;
pub mod models_yml;
pub mod reads;
pub mod state;
pub mod sync;
pub mod upgrade;

pub use control::Control;
pub use error::MimicError;
pub use gateway::{Gateway, ModelInfo};
pub use reads::Reads;
