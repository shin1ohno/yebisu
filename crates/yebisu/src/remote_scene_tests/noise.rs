//! Sounds, notifications and the badge of a host, as the app hears of them.
use super::{
    stage::{Stage, app},
    support::{self, Outcome},
};
use crate::{
    notifications::{Sound, sound::Source},
    remote_scene::SurfaceEvent,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{cell::RefCell, rc::Rc};
use yebisu_scene_wire::{ClientControl, HostControl, Notes};

type Events = Rc<RefCell<Vec<SurfaceEvent>>>;

fn events(stage: &mut Stage) -> Events {
    let events = Events::default();
    let heard = events.clone();
    let surface = stage.surface.clone();
    stage.cx.update(|_, cx| {
        cx.subscribe(&surface, move |_, event, _| {
            heard.borrow_mut().push(event.clone());
        })
        .detach();
    });
    events
}

fn sound(name: &str) -> HostControl {
    HostControl::Sound {
        name: name.to_owned(),
    }
}

fn badge(text: &str) -> HostControl {
    HostControl::Badge {
        text: text.to_owned(),
    }
}

/// Everything said before this picture has been heard once it is there.
fn all_of(stage: &mut Stage, events: &Events, shade: u8) -> Outcome<Vec<SurfaceEvent>> {
    stage.show(1, shade, Notes::default())?;
    Ok(events.take())
}

#[test]
fn a_sound_file_of_the_host_is_read_and_only_then_played() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let events = events(&mut stage);
    for name in ["done", "blocked", "no-such-name", "/a/../b.wav"] {
        stage.host.say(&sound(name))?;
    }
    let built_in = |sound| SurfaceEvent::Sound(Source::BuiltIn(sound));
    let heard = all_of(&mut stage, &events, 2)?;
    assert_eq!(heard, [built_in(Sound::Done), built_in(Sound::Request)]);

    stage.host.say(&sound("/a.wav"))?;
    assert_eq!(all_of(&mut stage, &events, 3)?, []);
    let ClientControl::Fetch { id, path, .. } = stage.said()? else {
        return Err("it does not ask for the file".into());
    };
    assert_eq!(path, "/a.wav");
    let content = |id, bytes: &[u8]| HostControl::Content {
        id,
        offset: 0,
        total: bytes.len() as u64,
        data: STANDARD.encode(bytes),
        error: String::new(),
    };
    stage.host.say(&content(id, b"RIFF"))?;
    let file = SurfaceEvent::Sound(Source::File(b"RIFF".as_slice().into()));
    assert_eq!(all_of(&mut stage, &events, 4)?, [file]);

    // Ended before it was here: nothing is played later.
    stage.host.say(&sound("/b.wav"))?;
    stage.host.say(&HostControl::SoundEnd {
        name: "/b.wav".to_owned(),
    })?;
    all_of(&mut stage, &events, 5)?;
    let ClientControl::Fetch { id, .. } = stage.said()? else {
        return Err("it does not ask for the file".into());
    };
    stage.host.say(&content(id, b"RIFF"))?;
    stage.host.say(&HostControl::SoundEnd {
        name: "/a.wav".to_owned(),
    })?;
    assert_eq!(all_of(&mut stage, &events, 6)?, [SurfaceEvent::SoundEnd]);
    Ok(())
}

#[test]
fn a_badge_ends_with_its_link() -> Outcome {
    let mut app = app();
    let around = crate::remote_scene::Around {
        hardware_keyboard: true,
        ..Default::default()
    };
    let mut stage = Stage::with(&mut app, around, support::quick())?;
    let events = events(&mut stage);
    for text in ["3", "3", "new", ""] {
        stage.host.say(&badge(text))?;
    }
    stage.host.say(&badge("5"))?;
    let counts = [3, 1, 0, 5].map(SurfaceEvent::Badge);
    assert_eq!(all_of(&mut stage, &events, 2)?, counts);

    let mut again = |said: Option<&str>, shade| -> Outcome<Vec<SurfaceEvent>> {
        stage.host.stream.shutdown(std::net::Shutdown::Both)?;
        stage.until("the loss", |this| !this.screen.is_live())?;
        stage.host = support::arrival(&stage.hosts)?;
        stage.host.greet()?;
        if let Some(said) = said {
            stage.host.say(&badge(said))?;
        }
        all_of(&mut stage, &events, shade)
    };
    assert_eq!(again(Some("5"), 3)?, [], "it stands still");
    assert_eq!(again(None, 4)?, [SurfaceEvent::Badge(0)]);
    Ok(())
}

#[test]
fn a_notification_keeps_its_tag() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let events = events(&mut stage);
    stage.host.say(&HostControl::Notify {
        tag: "t".to_owned(),
        title: "Build".to_owned(),
        body: String::new(),
    })?;
    stage.host.say(&HostControl::NotifyEnd {
        tag: "t".to_owned(),
    })?;
    let heard = all_of(&mut stage, &events, 2)?;
    let notify = SurfaceEvent::Notify {
        words: "a host: Build".to_owned(),
        tag: "t".to_owned(),
    };
    assert_eq!(heard, [notify, SurfaceEvent::NotifyEnd("t".to_owned())]);
    stage.act(|this, _, _| this.notification_opened("t".to_owned()));
    let opened = ClientControl::NotifyOpen {
        tag: "t".to_owned(),
    };
    assert_eq!(stage.said()?, opened);
    Ok(())
}
