//! The last model list each backend answered, shared by the app's tabs: a
//! tab whose own backend is still booting shows it at once instead of
//! "Loading models…", and its own `get_available_models` answer replaces it.
//! Kept in memory only: a launch starts from what its backends answer.

use std::collections::HashMap;

use gentle_core::backend::Backend;
use gpui_kit::{App, Global};

use super::state::ModelInfo;

#[derive(Default)]
struct KnownModels(HashMap<Backend, Vec<ModelInfo>>);

impl Global for KnownModels {}

/// What `backend` answered last, for the next tab that starts there.
pub(super) fn remember(backend: &Backend, models: &[ModelInfo], cx: &mut App) {
    cx.default_global::<KnownModels>()
        .0
        .insert(backend.clone(), models.to_vec());
}

/// What `backend` answered last in this launch; empty when it hasn't yet.
pub(super) fn known(backend: &Backend, cx: &App) -> Vec<ModelInfo> {
    cx.try_global::<KnownModels>()
        .and_then(|known| known.0.get(backend))
        .cloned()
        .unwrap_or_default()
}
