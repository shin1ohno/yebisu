//! Tab maps: what they are made of on each Herdr, and where they are drawn.
use super::*;
use crate::{
    core::{
        TabInfo,
        pane_tree::{Axis, Child, Node},
    },
    shell::{
        HerdrKind,
        herdr2_frame::CoreStatus,
        search::tests::{terminal, wait},
    },
};
use gpui::{TestAppContext, px, size};
use yebisu_parity::map::{Drawn, MapSpec, Mark, spoken};

#[path = "pane_map_tests/covered.rs"]
mod covered;
#[path = "pane_map_tests/look.rs"]
mod look;
#[path = "pane_map_tests/maps.rs"]
mod maps;
#[path = "pane_map_tests/one_pane.rs"]
mod one_pane;
#[path = "pane_map_tests/sheet.rs"]
mod sheet_tests;
