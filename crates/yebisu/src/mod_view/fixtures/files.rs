//! The files behind the fixtures' pictures, and the runner's part of an asset
//! transfer. There is no line to a runner yet, so [`fetch`] answers with
//! these; the bytes still go through the renderer's own asset receiver.
use super::{Session, id, publication};
use crate::mod_view::{Error, Result, scene::Asset};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use yebisu_mod_renderer::SharedScopes;
use yebisu_mod_wire as wire;
use yebisu_mod_wire::{Component, Counter, Op};

/// The data channel of a transfer.
const CHANNEL: u32 = 7;

const ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14"><circle cx="7" cy="7" r="6"/></svg>"#;

/// File `name`: its bytes, kind and size.
fn file(name: &str) -> Result<(Vec<u8>, wire::AssetKind, u32, u32)> {
    if name == "icon" {
        return Ok((ICON.to_vec(), wire::AssetKind::Svg, 14, 14));
    }
    let (width, height) = if name == "grid" { (200, 100) } else { (2, 2) };
    // Another name is another picture.
    let shade = name.bytes().fold(0, u8::wrapping_add);
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|at| match (name, (at % width) % 50) {
            ("grid", 25) => [0, 0, 0],
            ("grid", _) => [255, 255, 255],
            (_, column) => [shade, 40 * column as u8, 160],
        })
        .collect();
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(&pixels, width, height, ExtendedColorType::Rgb8)
        .map_err(|_| Error::UnknownFixture(name.into()))?;
    Ok((bytes, wire::AssetKind::Png, width, height))
}

/// What a publication says of file `name`.
pub(crate) fn manifest(name: &str) -> Result<wire::AssetManifest> {
    let (bytes, kind, width, height) = file(name)?;
    Ok(wire::AssetManifest {
        id: name.into(),
        digest: wire::bytes_digest(&bytes),
        kind,
        encoded_bytes: bytes.len(),
        decoded_bytes: (width * height * 4) as usize,
        width: width as usize,
        height: height as usize,
    })
}

/// A node that shows file `name`.
pub(crate) fn picture(component: Component, name: &str, ops: Vec<Op>) -> Result<wire::Node> {
    let mut node = super::with(component, None, &[], ops);
    let manifest = manifest(name)?;
    node.asset = Some(wire::AssetRef {
        id: manifest.id,
        digest: manifest.digest,
    });
    Ok(node)
}

/// The bytes of `asset`, as a runner sends them: a reply on the control
/// channel, then the file in chunks, checked against the manifest.
pub(crate) fn fetch(asset: &Asset) -> Result<Vec<u8>> {
    let manifest = asset.manifest.clone();
    let (bytes, ..) = file(&manifest.id)?;
    let named = wire::AssetRef {
        id: manifest.id.clone(),
        digest: manifest.digest.clone(),
    };
    let mut node = super::with(Component::Image, None, &[], Vec::new());
    node.asset = Some(named.clone());
    let mut publish = publication(1, 1, vec![node])?;
    publish.asset_manifests = vec![manifest];
    let mut session = Session::new()?;
    session.adopt(publish)?;
    session.deliver(named, &bytes)
}

impl Session {
    fn deliver(&mut self, asset: wire::AssetRef, bytes: &[u8]) -> Result<Vec<u8>> {
        let request_id = format!("asset-{}", asset.digest.as_str());
        let mut scopes = SharedScopes {
            host: &mut self.host,
            app: &mut self.app,
        };
        let request = wire::AssetRequest {
            request_id: request_id.clone(),
            asset: asset.clone(),
        };
        self.receiver.request_asset(request, &mut scopes)?;
        let chunks = bytes.chunks(wire::limits::CHUNK_BYTES);
        let reply = wire::AssetReply {
            request_id: request_id.clone(),
            asset,
            channel: CHANNEL,
            total_bytes: bytes.len(),
            chunk_count: chunks.len(),
        };
        let envelope = wire::Envelope::new(
            self.context.session.clone(),
            self.context.scope.clone(),
            self.context.owner_fence,
            request_id.clone(),
            Counter(2),
            reply,
        );
        self.receiver.begin_asset(&envelope)?;
        for (index, bytes) in (0..).zip(chunks) {
            let bytes = bytes.to_vec();
            let frame = wire::DataChunk { index, bytes }.to_frame(CHANNEL)?;
            self.receiver.push_asset_frame(&request_id, &frame)?;
        }
        Ok(self.receiver.finish_asset(&request_id, &mut scopes)?)
    }
}

/// The overlay `name` of the fixture copy.
pub(super) fn overlay(name: &str, pub_rev: Counter) -> Result<wire::Overlay> {
    Ok(wire::Overlay {
        kind: wire::OverlayKind::Overlay,
        toast: None,
        id: name.into(),
        parent_pub: pub_rev,
        copy: "fixture".into(),
        incarnation: id(3)?,
        pub_rev,
    })
}
