//! Who published a scene: revisions compare only within one source.
use yebisu_mod_wire as wire;

/// The runner's boot and the mod copy it runs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    pub(crate) boot: wire::Id128,
    scope: wire::Scope,
    /// The mod's name, as its host wrote it.
    name: String,
}

impl Source {
    pub(crate) fn of(context: &wire::ReceiveContext, name: &str) -> Self {
        Self {
            boot: context.session.boot.clone(),
            scope: context.scope.clone(),
            name: name.into(),
        }
    }

    /// The mod's name, as its host wrote it.
    pub(crate) fn name(&self) -> Option<&str> {
        Some(self.name.as_str()).filter(|name| !name.is_empty())
    }

    /// The copy's ID on its host.
    pub(crate) fn copy(&self) -> Option<&str> {
        match &self.scope {
            wire::Scope::Copy { id, .. } => Some(id),
            wire::Scope::Session {} => None,
        }
    }
}
