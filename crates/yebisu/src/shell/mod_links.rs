//! A link in a mod's text follows the rule of a link in a pane (owner
//! decision 2026-12-01): its words can name another address than it has, so a
//! press with Command opens it once that address was seen, a long press or a
//! secondary click shows the card with it (`terminal_links/touch.rs`), and a
//! plain tap is the mod's, as on any other word. Every region that draws a mod sends its hits through `mod_link_hit`
//! and its element through `region`.
use crate::{
    app::Smoke,
    front_layer::FrontLayers,
    mod_view::{Hit, LinkAt, LinkPress, Scene, TextHit},
};
use gpui::{
    Context, DispatchPhase, Div, HitboxBehavior, LongPressEvent, MouseDownEvent, MouseMoveEvent,
    Pixels, Point, ScrollEvent, Stateful, TouchPhase, Window, canvas, prelude::*,
};
use std::sync::Arc;

/// A region that draws a mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModSurface {
    /// M2, beside the terminal or over it.
    Dock,
    /// The mod's copy and the ID of its overlay.
    Window(String, String),
}

/// Where a link card's link was read. The card holds the publication, so no
/// other one can be taken for it.
#[derive(Clone, Debug)]
pub(crate) struct ModLink {
    pub(crate) surface: ModSurface,
    pub(crate) publication: Arc<Scene>,
    pub(crate) at: Point<Pixels>,
    /// The height of the link's line.
    pub(crate) line: Pixels,
}

impl Smoke {
    /// Whether the person still sees the publication `link` was read from.
    pub(crate) fn mod_link_current(&self, link: &ModLink) -> bool {
        self.mod_publication(&link.surface)
            .is_some_and(|now| Arc::ptr_eq(&now, &link.publication))
    }

    /// Where `link` was read, on a mod that is still seen at `surface`.
    pub(crate) fn mod_link(&self, surface: &ModSurface, link: &LinkAt) -> Option<ModLink> {
        Some(ModLink {
            surface: surface.clone(),
            publication: self.mod_publication(surface)?,
            at: link.at,
            line: link.line,
        })
    }

    /// The publication on the screen at `surface`, if it is the mod's latest
    /// and takes input.
    pub(crate) fn mod_publication(&self, surface: &ModSurface) -> Option<Arc<Scene>> {
        match surface {
            ModSurface::Dock => {
                let docked = self.docked_mod().filter(|state| !state.inert())?;
                docked.scene.clone()
            }
            ModSurface::Window(copy, overlay) => {
                let drawn = self.shell.mod_windows.publication(copy, overlay)?;
                let mods = self.mods_with_windows();
                let latest = mods.iter().find(|shown| shown.copy == *copy)?;
                (!latest.refused && Arc::ptr_eq(&latest.scene, &drawn)).then_some(drawn)
            }
        }
    }

    /// Does what `hit` asks of the shell, for the mod at `surface`. What is
    /// left of it goes to the mod.
    pub(super) fn mod_link_hit(
        &mut self,
        surface: &ModSurface,
        hit: Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Hit> {
        let claim = |window: &mut Window, cx: &mut Context<Self>| {
            window.prevent_default();
            cx.stop_propagation();
        };
        match hit {
            Hit::Link(link, press) => {
                let took = match press {
                    LinkPress::Over => {
                        self.link_hover_mod(surface, link, cx);
                        return None;
                    }
                    LinkPress::Click(own) => {
                        let took = self.command_press_mod(surface, &link, own, window, cx);
                        if took {
                            self.terminal.url_actions.repeat.take();
                        }
                        took
                    }
                    LinkPress::Secondary => {
                        self.url_card_show_mod(surface, &link, false, window, cx)
                    }
                    LinkPress::Hold => self.url_card_show_mod(surface, &link, true, window, cx),
                };
                if took {
                    claim(window, cx);
                    return None;
                }
                let (node, spot) = link.select?;
                claim(window, cx);
                Some(Hit::Text(node, TextHit::Word(spot)))
            }
            // A card goes with any key; Escape does nothing else.
            Hit::Key(key) if self.url_card_key(&key, cx) => None,
            hit => Some(hit),
        }
    }
}

/// `element`, a region of a mod, over the terminal: a press, a touch or a
/// scroll in it never reaches the terminal, and closes a link card first.
pub(super) fn region(
    element: Stateful<Div>,
    surface: ModSurface,
    front_layers: FrontLayers,
    cx: &mut Context<Smoke>,
) -> Stateful<Div> {
    let owner = cx.entity().downgrade();
    let scrolled_mod = surface.clone();
    let layer = canvas(
        move |bounds, window, _| {
            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            front_layers.push(hitbox.clone());
            hitbox
        },
        move |_, hitbox, window, _| {
            let (pressed, press) = (hitbox.clone(), owner.clone());
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && pressed.is_hovered(window)
                    && press
                        .update(cx, |this, cx| this.url_card_outside_down(cx))
                        .unwrap_or_default()
                {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let moved = owner.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                // Asked after the texts, which said so if a link is here.
                if phase == DispatchPhase::Bubble {
                    let at = event.position;
                    let _ = moved.update(cx, |this, cx| {
                        this.link_hover_left_mod(&surface, Some(at), cx);
                    });
                }
            });
            let (scrolled, scroll) = (hitbox.clone(), owner.clone());
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && scrolled.should_handle_scroll(window) {
                    // The view may be gone; it has no card then.
                    let _ = scroll.update(cx, |this, cx| {
                        this.url_card_outside_scroll(cx);
                        this.link_hover_left_mod(&scrolled_mod, None, cx);
                    });
                }
            });
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && event.phase == TouchPhase::Started
                    && hitbox.is_hovered_at(event.start_position, window)
                {
                    // A new press replaces any card, whatever it becomes.
                    let _ = owner.update(cx, |this, cx| {
                        this.revoke_url_card(None);
                        cx.notify();
                    });
                }
            });
        },
    );
    element
        .child(layer.absolute().size_full())
        // The terminal hears the keyboard only while it has the keys.
        .on_modifiers_changed(cx.listener(|this, event, _, cx| {
            this.link_hover_modifiers(event, cx);
        }))
}

#[cfg(test)]
#[path = "mod_links_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
