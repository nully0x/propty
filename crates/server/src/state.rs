use std::sync::Arc;

use propty_identity::IdentityUseCases;
use propty_projects::ProjectsUseCases;

/// The use cases of every module, as the composition root wired them.
#[derive(Clone)]
pub struct AppState {
    pub identity: Arc<dyn IdentityUseCases>,
    pub projects: Arc<dyn ProjectsUseCases>,
}
