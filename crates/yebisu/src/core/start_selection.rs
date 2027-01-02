use super::{DocRows, InitialDocSelection, doc_tabs::DocTabs, store::Workspace};

pub(super) fn apply(
    selection: Option<InitialDocSelection>,
    name: &str,
    focus: Option<&str>,
    doc: &mut DocTabs,
    workspace: &mut Workspace,
) -> crate::Result<()> {
    let Some(selection) = selection else {
        return Ok(());
    };
    if name != "default"
        || focus.is_some()
        || matches!(&selection, InitialDocSelection::Space(id) if id.is_empty())
    {
        return Err(crate::Error::CoreDocSelectionInvalid);
    }
    let catalog = doc
        .catalog(workspace)
        .ok_or(crate::Error::CoreDocSelectionUnavailable)?;
    let DocRows::Readable(spaces) = catalog.state else {
        return Err(crate::Error::CoreDocSelectionUnavailable);
    };
    let space = match selection {
        InitialDocSelection::Space(id) => {
            let mut spaces = spaces.iter().chain(&catalog.unplaced);
            if !spaces.any(|space| space.id == id) {
                return Err(crate::Error::CoreDocSelectionGone);
            }
            Some(id)
        }
        InitialDocSelection::Local => {
            if catalog.local.is_empty() {
                return Err(crate::Error::CoreDocSelectionGone);
            }
            None
        }
    };
    doc.select(space, workspace);
    Ok(())
}
