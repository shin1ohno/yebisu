//! The control messages of the file picker, of files, of pasting, of sounds
//! and of notifications.

mod support;

use serde_json::{Value, json};
use support::{Outcome, messages};
use yebisu_scene_wire::{
    ClientControl, ClientMessage, FolderEntry, FolderPage, FrameDecoder, HostControl, Pick, Update,
    Viewport,
};

fn from_client(control: &ClientControl) -> Outcome<Value> {
    let bytes = ClientMessage::Control(control.clone()).to_bytes(1)?;
    let read = messages(&bytes)?;
    let [message] = read.as_slice() else {
        return Err("not one message".into());
    };
    assert_eq!(
        ClientMessage::read(message)?,
        ClientMessage::Control(control.clone())
    );
    Ok(serde_json::from_slice(&message.body)?)
}

fn from_host(control: &HostControl) -> Outcome<Value> {
    let read = messages(&control.to_bytes(1)?)?;
    let [message] = read.as_slice() else {
        return Err("not one message".into());
    };
    let viewport = Viewport {
        width: 100,
        height: 80,
        scale: 2.0,
    };
    let update = FrameDecoder::new(viewport)?.apply(message)?;
    assert_eq!(update, Update::Control(control.clone()));
    Ok(serde_json::from_slice(&message.body)?)
}

#[test]
fn a_picker_is_asked_for_and_answered() -> Outcome {
    let pick = HostControl::Pick {
        id: 3,
        pick: Pick {
            prompt: "Use this".to_owned(),
            files: true,
            multiple: true,
            ..Pick::default()
        },
    };
    let expected = json!({
        "t": "pick", "id": 3, "prompt": "Use this", "files": true, "folders": false,
        "multiple": true,
    });
    assert_eq!(from_host(&pick)?, expected);
    let save = HostControl::Pick {
        id: 4,
        pick: Pick {
            new_name: Some(String::new()),
            ..Pick::default()
        },
    };
    assert_eq!(from_host(&save)?["new_name"], "");

    let browse = ClientControl::Browse {
        id: 3,
        path: "/home/me".to_owned(),
        offset: 200,
    };
    let expected = json!({"t": "browse", "id": 3, "path": "/home/me", "offset": 200});
    assert_eq!(from_client(&browse)?, expected);
    let folder = HostControl::Folder {
        id: 3,
        page: FolderPage {
            path: "/home/me".to_owned(),
            parent: Some("/home".to_owned()),
            offset: 200,
            total: 202,
            entries: vec![
                FolderEntry {
                    name: "src".to_owned(),
                    folder: true,
                    bytes: 0,
                },
                FolderEntry {
                    name: "a.txt".to_owned(),
                    folder: false,
                    bytes: 12,
                },
            ],
            error: String::new(),
        },
    };
    let expected = json!({
        "t": "folder", "id": 3, "path": "/home/me", "parent": "/home", "offset": 200,
        "total": 202, "entries": [
            {"name": "src", "folder": true, "bytes": 0},
            {"name": "a.txt", "bytes": 12},
        ],
    });
    assert_eq!(from_host(&folder)?, expected);

    for paths in [None, Some(vec!["/home/me/a.txt".to_owned()])] {
        let expected = json!({"t": "picked", "id": 3, "paths": paths});
        assert_eq!(
            from_client(&ClientControl::Picked { id: 3, paths })?,
            expected
        );
    }
    Ok(())
}

#[test]
fn pasting_and_notifications() -> Outcome {
    let paste = ClientControl::Paste {
        win: 1,
        text: "漢字\n".to_owned(),
    };
    let expected = json!({"t": "paste", "win": 1, "text": "漢字\n"});
    assert_eq!(from_client(&paste)?, expected);
    let tag = "mod/build".to_owned();
    let opened = ClientControl::NotifyOpen { tag: tag.clone() };
    let expected = json!({"t": "notify_open", "tag": "mod/build"});
    assert_eq!(from_client(&opened)?, expected);
    let expected = json!({"t": "notify_end", "tag": "mod/build"});
    assert_eq!(from_host(&HostControl::NotifyEnd { tag })?, expected);
    Ok(())
}

#[test]
fn files_and_sounds() -> Outcome {
    let path = "/home/me/a.png".to_owned();
    let fetch = ClientControl::Fetch {
        id: 2,
        path: path.clone(),
        offset: 5_000_000_000,
    };
    let expected = json!({"t": "fetch", "id": 2, "path": path, "offset": 5_000_000_000_u64});
    assert_eq!(from_client(&fetch)?, expected);
    let content = HostControl::Content {
        id: 2,
        offset: 0,
        total: 3,
        data: "AQID".to_owned(),
        error: String::new(),
    };
    let expected = json!({"t": "content", "id": 2, "offset": 0, "total": 3, "data": "AQID"});
    assert_eq!(from_host(&content)?, expected);
    let copied = HostControl::ClipboardFile {
        path: path.clone(),
        mime: "image/png".to_owned(),
    };
    let expected = json!({"t": "clipboard_file", "path": path, "mime": "image/png"});
    assert_eq!(from_host(&copied)?, expected);
    let name = "done".to_owned();
    let expected = json!({"t": "sound_end", "name": "done"});
    assert_eq!(from_host(&HostControl::SoundEnd { name })?, expected);
    Ok(())
}
