use std::sync::Arc;

use propty_identity::IdentityUseCases;

/// The use cases of every module, as the composition root wired them.
#[derive(Clone)]
pub struct AppState {
    pub identity: Arc<dyn IdentityUseCases>,
}
