//! Which picture a node shows. The bytes come later, through the wire's
//! asset messages alone: a path or an address in a mod is never opened.
use yebisu_mod_wire as wire;

/// One entry of the publication's asset manifests, checked by the receiver.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asset {
    pub(crate) manifest: wire::AssetManifest,
}

impl Asset {
    /// What the bytes are; two names for the same bytes are one picture.
    pub(crate) fn digest(&self) -> &str {
        self.manifest.digest.as_str()
    }

    /// Its size in pixels, drawn as points where the mod gives none.
    pub(crate) fn size(&self) -> (f32, f32) {
        (self.manifest.width as f32, self.manifest.height as f32)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    /// `None` when the publication does not say which.
    pub(crate) asset: Option<Asset>,
    /// Enlarged, each pixel stays a sharp square.
    pub(crate) pixelated: bool,
    /// Drawn in the text colour around it (`svg`).
    pub(crate) inked: bool,
}

impl Picture {
    pub(super) fn of(node: &wire::Node, manifests: &[wire::AssetManifest]) -> Self {
        let named = node.asset.as_ref().and_then(|asset| {
            manifests
                .iter()
                .find(|manifest| manifest.id == asset.id && manifest.digest == asset.digest)
        });
        Self {
            asset: named.map(|manifest| Asset {
                manifest: manifest.clone(),
            }),
            pixelated: false,
            inked: node.component == wire::Component::Svg,
        }
    }
}
