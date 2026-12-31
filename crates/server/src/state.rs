use std::sync::Arc;

use propty_assets::AssetsUseCases;
use propty_identity::IdentityUseCases;
use propty_ledger::LedgerUseCases;
use propty_projects::ProjectsUseCases;

/// The use cases of every module, as the composition root wired them.
#[derive(Clone)]
pub struct AppState {
    pub identity: Arc<dyn IdentityUseCases>,
    pub projects: Arc<dyn ProjectsUseCases>,
    pub ledger: Arc<dyn LedgerUseCases>,
    pub assets: Arc<dyn AssetsUseCases>,
}
