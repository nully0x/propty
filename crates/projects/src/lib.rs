pub mod adapters;
pub mod domain;
pub mod ports;
pub mod service;

pub use ports::inbound::{ProjectDirectory, ProjectsUseCases};
pub use service::ProjectsService;

#[cfg(any(test, feature = "testing"))]
pub mod in_memory;
