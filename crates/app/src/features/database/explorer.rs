//! The object explorer (T4b).

use gpui_kit::Context;

use super::DatabaseView;

impl DatabaseView {
    /// A form changed the server: read the open folders again.
    pub(super) fn explorer_changed(&mut self, _cx: &mut Context<Self>) {}
}
