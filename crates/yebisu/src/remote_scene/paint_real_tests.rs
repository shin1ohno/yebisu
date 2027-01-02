//! Pictures of the test campaign, named as for the test of the same kind in
//! yebisu-scene-wire (`YEBISU_SCENE_PICTURES`, a directory): what they cost to
//! paint. In a release build:
//!
//! ```sh
//! YEBISU_SCENE_PICTURES=... cargo test --release -p yebisu campaign -- --nocapture
//! ```
use super::*;
use yebisu_scene_wire::{FrameDecoder, FrameEncoder, HostControl, Update, read_message};

/// As the surface gets it: tidied by the encoder, checked by the decoder.
fn sent(scene: &Scene) -> Outcome<Scene> {
    let viewport = Viewport {
        width: scene.width,
        height: scene.height,
        scale: scene.scale,
    };
    let mut encoder = FrameEncoder::new(1, viewport)?;
    encoder.set_main(scene.window);
    let mut decoder = FrameDecoder::new(viewport)?;
    let encoded = encoder
        .encode(scene, &yebisu_scene_wire::Notes::default())?
        .ok_or("nothing")?;
    let open = HostControl::Window {
        win: scene.window,
        title: String::new(),
        main: true,
    };
    let bytes = [open.to_bytes(1)?, encoded.bytes].concat();
    let mut bytes = bytes.as_slice();
    while let Some(message) = read_message(&mut bytes)? {
        if let Update::Frame(frame) = decoder.apply(&message)? {
            return Ok(Scene::clone(&frame.scene));
        }
    }
    Err("no frame".into())
}

fn middle_and_most(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let at = |part: usize| times.get(times.len() * part / 1000).copied();
    format!(
        "median {:?}, 99% {:?}, most {:?}",
        at(500).unwrap_or_default(),
        at(990).unwrap_or_default(),
        times.last().copied().unwrap_or_default()
    )
}

#[test]
fn pictures_of_the_campaign_are_painted_quickly() -> Outcome {
    let Ok(directory) = std::env::var("YEBISU_SCENE_PICTURES") else {
        return Ok(());
    };
    let mut files: Vec<_> = std::fs::read_dir(directory)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|name| name == "frame"))
        .collect();
    files.sort();
    let (mut first, mut again, mut made) = (Vec::new(), Vec::new(), Vec::new());
    let (mut omitted, mut unfinished) = (0, 0);
    let mut studio: Option<Studio> = None;
    for path in &files {
        // The campaign may be writing its newest one.
        let Ok((scene, _)) = recorded::Recording::picture(&std::fs::read(path)?) else {
            continue;
        };
        let scene = sent(&scene)?;
        let mut room = match studio.take() {
            Some(room) => room,
            None => Studio::new(scene.clone(), Store::default())?,
        };
        room.cx.update_entity(&room.picture.clone(), |this, _| {
            this.epoch += 1;
            this.scene = Arc::new(scene);
        });
        let (worker, took) = room.time()?;
        made.push(worker);
        first.push(took);
        omitted += usize::from(room.omitted() > 0);
        unfinished += usize::from(room.cx.read_entity(&room.picture, |this, _| this.more));
        let mut best = Duration::MAX;
        for _ in 0..3 {
            best = best.min(room.time()?.1);
        }
        again.push(best);
        studio = Some(room);
    }
    println!("{} pictures", first.len());
    println!(
        "  looked through, and made on a worker: {}",
        middle_and_most(made)
    );
    println!("  the first time: {}", middle_and_most(first));
    println!("  again:          {}", middle_and_most(again));
    println!("  {omitted} with something left out, {unfinished} that needed a second picture");
    Ok(())
}
