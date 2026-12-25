use super::Values;
use crate::{Error, Result};
use std::{fs, io::Read as _, path::Path};

pub(super) fn load(root: &Path) -> Result<Values> {
    let file = match fs::File::open(root.join("yebisu-settings.json")) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Values::default()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err(Error::Settings("file exceeds 4096 bytes".into()));
    }
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| Error::Settings(e.to_string()))?;
    if value["version"] != 1 || value["language"] != "en-US" {
        return Err(Error::Settings("unsupported schema or language".into()));
    }
    let boolean = |key| {
        value[key]
            .as_bool()
            .ok_or_else(|| Error::Settings(format!("invalid {key}")))
    };
    let optional_boolean = |key, default| match value.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| Error::Settings(format!("invalid {key}"))),
    };
    let mut values = Values {
        notifications: crate::notifications::Policy::decode(value.get("notifications"))?,
        theme: crate::theme_picker::read_local(&value)
            .map_err(|_| Error::Settings("unsupported local theme".into()))?,
        host_theme: crate::theme_picker::ghostty::read_local(&value),
        font: super::font::TerminalFont::from_json(&value)?,
        compact: boolean("compact")?,
        terminal_priority: boolean("terminal_priority")?,
        board_hidden: boolean("board_hidden")?,
        drag_select: optional_boolean("drag_select", true)?,
        copy_on_select: optional_boolean("copy_on_select", false)?,
        agent_groups: super::agent_groups::load(&value),
        feel: super::feel::Feel {
            scroll_speed: super::feel::load(&value),
            ..Default::default()
        },
        text_scale: super::text_scale::load(&value),
        look: super::look::load(root, &value),
        terminal_look: super::terminal_look::TerminalLook {
            cursor: super::terminal_look::load(&value),
            ..Default::default()
        },
        ..Values::default()
    };
    super::input_options::load(&value, &mut values);
    Ok(values)
}

pub(super) fn save(root: &Path, values: &Values) -> Result<()> {
    values.font.validate()?;
    super::theme_file::save(root, values.look.imported.as_deref())?;
    let mut document = match fs::File::open(root.join("yebisu-settings.json")) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(4097).read_to_end(&mut bytes)?;
            if bytes.len() > 4096 {
                return Err(Error::Settings("file exceeds 4096 bytes".into()));
            }
            serde_json::from_slice::<serde_json::Value>(&bytes)
                .map_err(|_| Error::Settings("invalid local settings".into()))?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(error) => return Err(error.into()),
    };
    crate::theme_picker::patch_local(&mut document, values.theme)
        .map_err(|_| Error::Settings("invalid local settings".into()))?;
    let fields = serde_json::json!({"version":1,"language":"en-US",
            "notifications": values.notifications.encode(),
            "compact":values.compact,"terminal_priority":values.terminal_priority,
            "board_hidden":values.board_hidden,
            "drag_select":values.drag_select,"copy_on_select":values.copy_on_select});
    if let (Some(document), Some(fields)) = (document.as_object_mut(), fields.as_object()) {
        document.extend(fields.clone());
    }
    if let Some(document) = document.as_object_mut() {
        super::input_options::save(document, values);
        super::agent_groups::save(document, values.agent_groups);
        super::text_scale::save(document, values.text_scale);
        values.font.save(document);
        super::look::save(document, &values.look);
        super::terminal_look::save(document, values.terminal_look.cursor);
        super::feel::save(document, values.feel.scroll_speed);
        crate::theme_picker::ghostty::patch_local(document, &values.host_theme);
    }
    let bytes = serde_json::to_vec(&document)
        .map_err(|_| Error::Settings("invalid local settings".into()))?;
    if bytes.len() > 4096 {
        return Err(Error::Settings("file exceeds 4096 bytes".into()));
    }
    let (name, pending) = ("yebisu-settings.json", "yebisu-settings.pending");
    Ok(crate::persist::write_atomic(root, name, pending, &bytes)?)
}
