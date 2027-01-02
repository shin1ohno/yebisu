//! What a device keeps of the app's calls (docs/input-core.md, "What a
//! device reports"): nothing of what was typed, and enough to play it again.
//! That a played trace tells the truth is tested in yebisu-input-lab.
mod trace {
    mod counts;
    mod keeps;
    mod secrets;
    mod text;
}
